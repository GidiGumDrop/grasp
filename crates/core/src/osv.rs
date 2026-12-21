//! Convert vulnerability scanner JSON reports (OSV-Scanner, `cargo audit`, `pip-audit`,
//! `npm audit`) into grasp external JSONL facts: `vuln(Package, AdvisoryId, Severity)`.
//!
//! Pairs with a short `.lp` rule referencing `external("vuln", 3).` to flag only *reachable*
//! vulnerable packages actually imported by production code.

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

fn norm_pkg(name: &str) -> String {
    name.trim().replace('-', "_").to_ascii_lowercase()
}

fn from_osv_scanner(root: &Value, out: &mut BTreeSet<Vuln>) {
    let Some(results) = root.get("results").and_then(Value::as_arr) else {
        return;
    };
    for res in results {
        let Some(pkgs) = res.get("packages").and_then(Value::as_arr) else {
            continue;
        };
        for p in pkgs {
            let Some(name) = p
                .get("package")
                .and_then(|x| x.get("name"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let Some(vulns) = p.get("vulnerabilities").and_then(Value::as_arr) else {
                continue;
            };
            for v in vulns {
                let Some(id) = v.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let sev = v
                    .get("database_specific")
                    .and_then(|d| d.get("severity"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                out.insert(Vuln {
                    package: norm_pkg(name),
                    id: id.into(),
                    severity: norm_sev(sev),
                });
            }
        }
    }
}

fn from_cargo_audit(root: &Value, out: &mut BTreeSet<Vuln>) {
    let Some(list) = root
        .get("vulnerabilities")
        .and_then(|v| v.get("list"))
        .and_then(Value::as_arr)
    else {
        return;
    };
    for item in list {
        let Some(pkg) = item
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(adv) = item.get("advisory") else {
            continue;
        };
        let Some(id) = adv.get("id").and_then(Value::as_str) else {
            continue;
        };
        let sev = adv
            .get("severity")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        out.insert(Vuln {
            package: norm_pkg(pkg),
            id: id.into(),
            severity: norm_sev(sev),
        });
    }
}

fn from_pip_audit(root: &Value, out: &mut BTreeSet<Vuln>) {
    let Some(deps) = root.get("dependencies").and_then(Value::as_arr) else {
        return;
    };
    for dep in deps {
        let Some(name) = dep.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(vulns) = dep.get("vulns").and_then(Value::as_arr) else {
            continue;
        };
        for v in vulns {
            let Some(id) = v.get("id").and_then(Value::as_str) else {
                continue;
            };
            out.insert(Vuln {
                package: norm_pkg(name),
                id: id.into(),
                severity: "unknown".into(),
            });
        }
    }
}

fn from_npm_audit(root: &Value, out: &mut BTreeSet<Vuln>) {
    let Some(vulns) = root.get("vulnerabilities").and_then(Value::as_obj) else {
        return;
    };
    // Skip cargo-audit shape which has `vulnerabilities.list`.
    if vulns.iter().any(|(k, _)| k == "list")
        && root
            .get("vulnerabilities")
            .and_then(|v| v.get("list"))
            .and_then(Value::as_arr)
            .is_some()
    {
        return;
    }
    for (pkg, info) in vulns {
        let sev = info
            .get("severity")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        let mut added = false;
        if let Some(via) = info.get("via").and_then(Value::as_arr) {
            for entry in via {
                if let Value::Obj(_) = entry {
                    let id = entry
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(|u| u.rsplit('/').next())
                        .or_else(|| entry.get("title").and_then(Value::as_str))
                        .unwrap_or("npm-advisory");
                    let esev = entry.get("severity").and_then(Value::as_str).unwrap_or(sev);
                    out.insert(Vuln {
                        package: pkg.trim().to_ascii_lowercase(),
                        id: id.into(),
                        severity: norm_sev(esev),
                    });
                    added = true;
                }
            }
        }
        if !added {
            out.insert(Vuln {
                package: pkg.trim().to_ascii_lowercase(),
                id: format!("npm:{pkg}"),
                severity: norm_sev(sev),
            });
        }
    }
}

/// Auto-detect scanner format and parse vulnerabilities into a sorted, deduplicated list.
pub fn parse_report(json_text: &str) -> Result<Vec<Vuln>, String> {
    let root = json_parse::parse(json_text)?;
    let mut out = BTreeSet::new();
    from_osv_scanner(&root, &mut out);
    from_cargo_audit(&root, &mut out);
    from_pip_audit(&root, &mut out);
    from_npm_audit(&root, &mut out);
    Ok(out.into_iter().collect())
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
}
