//! Convert vulnerability scanner JSON reports (OSV-Scanner, `cargo audit`, `pip-audit`,
//! `npm audit`) into grasp external JSONL facts: `vuln(Package, AdvisoryId, Severity)`.
//!
//! Pairs with a short `.lp` rule referencing `external("vuln", 3).` to flag only *reachable*
//! vulnerable packages actually imported by production code.

use crate::cvss;
use crate::json_parse::{self, Value};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Vuln {
    pub package: String,
    pub id: String,
    pub severity: String,
}

fn norm_sev(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        "critical" | "crit" => "critical".into(),
        "high" => "high".into(),
        "moderate" | "medium" | "med" => "medium".into(),
        "low" => "low".into(),
        _ => "unknown".into(),
    }
}

/// Python packages that are imported by another name than they are installed by.
const IMPORTED_AS: [(&str, &str); 22] = [
    ("attrs", "attr"),
    ("beautifulsoup4", "bs4"),
    ("django_rest_framework", "rest_framework"),
    ("djangorestframework", "rest_framework"),
    ("gitpython", "git"),
    ("grpcio", "grpc"),
    ("opencv_python", "cv2"),
    ("paho_mqtt", "paho"),
    ("pillow", "PIL"),
    ("protobuf", "google"),
    ("psycopg2_binary", "psycopg2"),
    ("pycrypto", "Crypto"),
    ("pycryptodome", "Crypto"),
    ("pyjwt", "jwt"),
    ("pyopenssl", "OpenSSL"),
    ("python_dateutil", "dateutil"),
    ("python_jose", "jose"),
    ("python_multipart", "multipart"),
    ("pyyaml", "yaml"),
    ("pyzmq", "zmq"),
    ("scikit_learn", "sklearn"),
    ("setuptools", "pkg_resources"),
];

/// The names that code may import a package by, as `imports_package` has them. Each package
/// manager writes names its own way.
fn imported(name: &str, ecosystem: &str) -> Vec<String> {
    let name = name.trim();
    let kept = ecosystem.split(':').next().unwrap_or(ecosystem);
    match kept.to_ascii_lowercase().as_str() {
        "npm" => return vec![name.to_ascii_lowercase()],
        "go" => return vec![name.to_string()],
        "crates.io" => return vec![name.replace('-', "_")],
        _ => {}
    }
    let name = name.replace('-', "_").to_ascii_lowercase();
    let other = IMPORTED_AS.iter().find(|(installed, _)| *installed == name);
    let other = other.map(|(_, by)| by.to_string());
    [name].into_iter().chain(other).collect()
}

/// The entry reached by following `keys`.
fn at<'v>(v: &'v Value, keys: &[&str]) -> Option<&'v Value> {
    keys.iter().try_fold(v, |v, key| v.get(key))
}

fn text<'v>(v: &'v Value, keys: &[&str]) -> Option<&'v str> {
    at(v, keys).and_then(Value::as_str)
}

fn list<'v>(v: &'v Value, keys: &[&str]) -> &'v [Value] {
    at(v, keys).and_then(Value::as_arr).unwrap_or_default()
}

/// How severe a score or a vector says something is.
fn scored(said: &str) -> Option<String> {
    let score = said.parse().ok().or_else(|| cvss::score(said))?;
    Some(cvss::named(score).into())
}

type Found = BTreeSet<Vuln>;

fn add(out: &mut Found, names: Vec<String>, id: &str, severity: String) {
    out.extend(names.into_iter().map(|package| Vuln {
        package,
        id: id.into(),
        severity: severity.clone(),
    }));
}

fn from_osv_scanner(root: &Value) -> Option<Found> {
    let mut out = Found::new();
    for res in at(root, &["results"])?.as_arr()? {
        for p in list(res, &["packages"]) {
            let Some(name) = text(p, &["package", "name"]) else {
                continue;
            };
            let ecosystem = text(p, &["package", "ecosystem"]).unwrap_or("");
            for v in list(p, &["vulnerabilities"]) {
                let Some(id) = text(v, &["id"]) else {
                    continue;
                };
                let grouped = |g: &&Value| {
                    let ids = list(g, &["ids"]).iter();
                    ids.filter_map(Value::as_str).any(|x| x == id)
                };
                let named = text(v, &["database_specific", "severity"]).map(norm_sev);
                let mut vectors = list(v, &["severity"]).iter();
                let severity = named
                    .or_else(|| vectors.find_map(|s| scored(text(s, &["score"])?)))
                    .or_else(|| {
                        let mut groups = list(p, &["groups"]).iter();
                        scored(text(groups.find(grouped)?, &["max_severity"])?)
                    });
                let severity = severity.unwrap_or_else(|| norm_sev(""));
                add(&mut out, imported(name, ecosystem), id, severity);
            }
        }
    }
    Some(out)
}

fn from_cargo_audit(root: &Value) -> Option<Found> {
    let mut out = Found::new();
    for item in at(root, &["vulnerabilities", "list"])?.as_arr()? {
        let (Some(name), Some(id)) = (
            text(item, &["package", "name"]),
            text(item, &["advisory", "id"]),
        ) else {
            continue;
        };
        let severity = text(item, &["advisory", "severity"]).map(norm_sev);
        let severity = severity.or_else(|| scored(text(item, &["advisory", "cvss"])?));
        let severity = severity.unwrap_or_else(|| norm_sev(""));
        add(&mut out, imported(name, "crates.io"), id, severity);
    }
    Some(out)
}

/// What `pip-audit` prints: an object, or in its older versions a list.
fn from_pip_audit(root: &Value) -> Option<Found> {
    let deps = match root {
        Value::Arr(deps) => deps,
        _ => at(root, &["dependencies"])?.as_arr()?,
    };
    let mut out = Found::new();
    for dep in deps {
        for id in list(dep, &["vulns"])
            .iter()
            .filter_map(|v| text(v, &["id"]))
        {
            if let Some(name) = text(dep, &["name"]) {
                add(&mut out, imported(name, "PyPI"), id, norm_sev(""));
            }
        }
    }
    Some(out)
}

/// The advisory that a link leads to, or what it is called.
fn npm_id(v: &Value) -> &str {
    let linked = text(v, &["url"]).and_then(|u| u.rsplit('/').next());
    linked
        .or_else(|| text(v, &["title"]))
        .unwrap_or("npm-advisory")
}

fn from_npm_audit(root: &Value) -> Option<Found> {
    let mut out = Found::new();
    // What npm 6, pnpm and yarn print.
    if let Some(advisories) = at(root, &["advisories"]).and_then(Value::as_obj) {
        for (_, v) in advisories {
            if let Some(name) = text(v, &["module_name"]) {
                let severity = norm_sev(text(v, &["severity"]).unwrap_or(""));
                add(&mut out, imported(name, "npm"), npm_id(v), severity);
            }
        }
        return Some(out);
    }
    for (name, info) in at(root, &["vulnerabilities"])?.as_obj()? {
        let severity = text(info, &["severity"]).unwrap_or("");
        let via = list(info, &["via"]).iter();
        // The others are names of packages that are the reason.
        let own: Vec<&Value> = via.filter(|v| v.as_obj().is_some()).collect();
        if own.is_empty() {
            let id = format!("npm:{name}");
            add(&mut out, imported(name, "npm"), &id, norm_sev(severity));
        }
        for v in own {
            let severity = norm_sev(text(v, &["severity"]).unwrap_or(severity));
            add(&mut out, imported(name, "npm"), npm_id(v), severity);
        }
    }
    Some(out)
}

/// Find out which scanner's report this is and read it, sorted and each vulnerability once. A
/// text that is no report is an error: a scan that failed must not look like one that found
/// nothing.
pub fn parse_report(json_text: &str) -> Result<Vec<Vuln>, String> {
    let root = json_parse::parse(json_text)?;
    let found = from_osv_scanner(&root)
        .or_else(|| from_cargo_audit(&root))
        .or_else(|| from_pip_audit(&root))
        .or_else(|| from_npm_audit(&root));
    let e = "this is no report of OSV-Scanner, cargo audit, pip-audit or npm audit";
    Ok(found.ok_or(e)?.into_iter().collect())
}

pub fn load(path: &Path) -> Result<Vec<Vuln>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse_report(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Export vulnerabilities as grasp external JSONL lines (`vuln/3`).
pub fn to_jsonl(vulns: &[Vuln], commit: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(c) = commit {
        out.push_str(&format!(
            "{{\"commit\": \"{}\"}}\n",
            crate::json::escape_str(c)
        ));
    }
    out.push_str("{\"provides\": \"vuln\"}\n");
    for v in vulns {
        out.push_str(&format!(
            "{{\"fact\": \"vuln\", \"args\": [\"{}\", \"{}\", \"{}\"]}}\n",
            crate::json::escape_str(&v.package),
            crate::json::escape_str(&v.id),
            crate::json::escape_str(&v.severity),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_osv_cargo_pip_and_npm_reports() {
        let osv = r#"{"results":[{"packages":[{"package":{"name":"my-pkg"},"vulnerabilities":[{"id":"GHSA-1234","database_specific":{"severity":"HIGH"}}]}]}]}"#;
        let v = parse_report(osv).unwrap();
        assert_eq!(
            v,
            vec![Vuln {
                package: "my_pkg".into(),
                id: "GHSA-1234".into(),
                severity: "high".into()
            }]
        );
        let cargo = r#"{"vulnerabilities":{"list":[{"advisory":{"id":"RUSTSEC-2026-0001","severity":"critical"},"package":{"name":"bad-crate"}}]}}"#;
        let v2 = parse_report(cargo).unwrap();
        assert_eq!(v2[0].package, "bad_crate");
        assert_eq!(v2[0].severity, "critical");
        let pip = r#"{"dependencies":[{"name":"requests","vulns":[{"id":"PYSEC-2026-1"}]}]}"#;
        let v3 = parse_report(pip).unwrap();
        assert_eq!(v3[0].id, "PYSEC-2026-1");
        let npm = r#"{"vulnerabilities":{"lodash":{"severity":"high","via":[{"url":"https://github.com/advisories/GHSA-abcd","severity":"high"}]}}}"#;
        let v4 = parse_report(npm).unwrap();
        assert_eq!(v4[0].id, "GHSA-abcd");
        let jsonl = to_jsonl(&v, Some("deadbeef"));
        assert!(jsonl.contains("\"commit\": \"deadbeef\""));
        assert!(jsonl.contains("\"fact\": \"vuln\""));
    }

    fn found(report: &str) -> Vec<(String, String, String)> {
        let all = parse_report(report).unwrap().into_iter();
        all.map(|v| (v.package, v.id, v.severity)).collect()
    }

    fn row(package: &str, id: &str, severity: &str) -> (String, String, String) {
        (package.into(), id.into(), severity.into())
    }

    #[test]
    fn packages_are_named_as_code_imports_them() {
        let osv = |ecosystem: &str, name: &str| {
            let package = format!(r#"{{"name": "{name}", "ecosystem": "{ecosystem}"}}"#);
            found(&format!(
                r#"{{"results": [{{"packages": [{{"package": {package}, "vulnerabilities": [{{"id": "X"}}]}}]}}]}}"#
            ))
        };
        assert_eq!(osv("npm", "lodash-es"), [row("lodash-es", "X", "unknown")]);
        let go = "github.com/Azure/go-autorest";
        assert_eq!(osv("Go", go), [row(go, "X", "unknown")]);
        assert_eq!(
            osv("crates.io", "time-macros"),
            [row("time_macros", "X", "unknown")]
        );
        assert_eq!(
            osv("PyPI", "PyYAML"),
            [row("pyyaml", "X", "unknown"), row("yaml", "X", "unknown")]
        );
    }

    #[test]
    fn severity_comes_from_scores_too() {
        let high = "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H";
        let cargo = format!(
            r#"{{"vulnerabilities": {{"list": [{{"advisory": {{"id": "R", "cvss": "{high}"}}, "package": {{"name": "a"}}}}]}}}}"#
        );
        assert_eq!(found(&cargo), [row("a", "R", "high")]);
        let osv = format!(
            r#"{{"results": [{{"packages": [{{"package": {{"name": "a"}},
                "vulnerabilities": [{{"id": "V", "severity": [{{"type": "CVSS_V3", "score": "{high}"}}]}}, {{"id": "G"}}],
                "groups": [{{"ids": ["V"]}}, {{"ids": ["G"], "max_severity": "9.8"}}]}}]}}]}}"#
        );
        assert_eq!(
            found(&osv),
            [row("a", "G", "critical"), row("a", "V", "high")]
        );
    }

    #[test]
    fn older_reports_are_read_and_others_are_refused() {
        let npm = r#"{"advisories": {"1": {"module_name": "minimist", "severity": "moderate", "url": "https://github.com/advisories/GHSA-1"}}}"#;
        assert_eq!(found(npm), [row("minimist", "GHSA-1", "medium")]);
        let pip = r#"[{"name": "flask", "vulns": [{"id": "P"}]}, {"name": "six", "vulns": []}]"#;
        assert_eq!(found(pip), [row("flask", "P", "unknown")]);
        assert_eq!(found(r#"{"vulnerabilities": {}}"#), []);
        for other in ["{}", "3", r#"{"error": {"code": "ENOLOCK"}}"#] {
            assert!(parse_report(other).is_err(), "{other}");
        }
    }
}
