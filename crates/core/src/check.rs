//! Facts + rules -> a verdict per rule: pass, violation, unknown or vacuous.

use crate::facts::{self, Facts, Patterns};
pub use crate::outcome::{Finding, Meta, Outcome, read};
use crate::program::Program;
use crate::rules::{RuleSet, Uses};
use crate::source::{self, Files, Stamp};
use grasp_engine::Engine;
use grasp_ir::Want;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What the rules can read, as the fact set's patterns. `def/4` is requested unconditionally
/// only when `examples` is true (so `grasp spec` can locate compliant exemplars).
fn patterns(rules: &RuleSet, examples: bool) -> (Patterns, Patterns, Want) {
    let flat = |u: &Uses| -> Vec<(String, Vec<Option<String>>)> {
        u.iter()
            .flat_map(|(p, pats)| pats.iter().map(move |a| (p.clone(), a.clone())))
            .collect()
    };
    let mut now = flat(&rules.used);
    if examples {
        now.retain(|(p, _)| p != "def");
        now.push(("def".into(), vec![None; 4]));
    }
    let base = flat(&rules.used_base);
    let want = Want::from_predicates(
        rules
            .used
            .keys()
            .chain(rules.used_base.keys())
            .map(String::as_str),
    );
    (
        facts::patterns(now.iter().map(|(p, a)| (p.as_str(), a.clone()))),
        facts::patterns(base.iter().map(|(p, a)| (p.as_str(), a.clone()))),
        want,
    )
}

fn apply(
    e: &mut Engine,
    add: &[impl AsRef<str>],
    remove: &[impl AsRef<str>],
) -> Result<(), String> {
    let mut buf = vec![];
    let staged = (|| {
        for f in remove {
            e.stage(f.as_ref(), false, &mut buf)?;
        }
        for f in add {
            e.stage(f.as_ref(), true, &mut buf)?;
        }
        Ok::<_, String>(())
    })();
    match staged {
        Ok(()) => {
            e.commit();
            Ok(())
        }
        Err(err) => {
            e.rollback();
            Err(err)
        }
    }
}

/// A loaded repository: `check` costs what changed since the last call. Raw file contents are
/// read lazily for findings and exemplars instead of being held permanently in RAM.
pub struct Session {
    pub root: PathBuf,
    pub rules: RuleSet,
    exclude: Vec<String>,
    program: Program,
    facts: Facts,
    engine: Engine,
    stamps: BTreeMap<String, Stamp>,
    manifests: BTreeMap<String, Vec<u8>>,
    base_rev: Option<String>,
    files: Files,
    base_files: Option<Files>,
    was: usize,
    external_facts: Vec<String>,
    missing_externals: Vec<String>,
    external_warnings: Vec<String>,
    last: Option<Outcome>,
}

struct ExternalData {
    facts: Vec<String>,
    provided: Vec<String>,
    warnings: Vec<String>,
}

fn load_external(
    root: &Path,
    paths: &[PathBuf],
    scip_paths: &[PathBuf],
    schema: &BTreeMap<String, usize>,
) -> Result<ExternalData, String> {
    let loaded = crate::external::load_files(root, paths, schema)?;
    let mut facts = loaded.facts;
    let mut provided = loaded.provided;
    for sp in scip_paths {
        let occs = crate::scip::load(sp)?;
        let text = crate::scip::to_jsonl(&occs, None);
        let label = sp.display().to_string();
        let (sf, spreds, warn) = crate::external::load_jsonl(&label, &text, None, schema)?;
        if let Some(w) = warn {
            return Err(w);
        }
        facts.extend(sf);
        provided.extend(spreds);
    }
    Ok(ExternalData {
        facts,
        provided,
        warnings: loaded.warnings,
    })
}

impl Session {
    pub fn new(rules: RuleSet, root: &Path, base: Option<&str>) -> Result<Session, String> {
        let base_files = base
            .map(|b| source::from_git(root, b, &rules.exclude))
            .transpose()?;
        let mut s = Session::with_files(rules, root, base_files)?;
        s.base_rev = base.map(String::from);
        // Snippets for deleted base files are fetched via `git show`, so drop the full bytes.
        s.base_files = None;
        Ok(s)
    }

    /// Load external JSONL facts and SCIP indexes into this session (replaces previous).
    pub fn set_external(
        &mut self,
        paths: &[PathBuf],
        scip_paths: &[PathBuf],
    ) -> Result<(), String> {
        let ext = load_external(&self.root, paths, scip_paths, &self.rules.external)?;
        let missing: Vec<String> = self
            .rules
            .external_used
            .iter()
            .filter(|p| !ext.provided.contains(p))
            .cloned()
            .collect();
        if ext.facts != self.external_facts {
            apply(&mut self.engine, &ext.facts, &self.external_facts)?;
            self.external_facts = ext.facts;
        }
        self.missing_externals = missing;
        self.external_warnings = ext.warnings;
        Ok(())
    }

    /// A session whose base revision is given as files.
    pub fn with_files(
        rules: RuleSet,
        root: &Path,
        base_files: Option<Files>,
    ) -> Result<Session, String> {
        let (now, base, want) = patterns(&rules, true);
        let mut s = Session {
            root: root.to_path_buf(),
            exclude: rules.exclude.clone(),
            program: Program::with_want(want),
            facts: Facts::new(now, base),
            engine: Engine::new(&rules.text)?,
            rules,
            stamps: BTreeMap::new(),
            manifests: BTreeMap::new(),
            base_rev: None,
            files: Files::new(),
            base_files,
            was: 0,
            external_facts: vec![],
            missing_externals: vec![],
            external_warnings: vec![],
            last: None,
        };
        s.missing_externals = s.rules.external_used.iter().cloned().collect();
        if let Some(b) = &s.base_files {
            let irs = s
                .program
                .irs(b.iter().map(|(p, c)| (p.clone(), c.clone())).collect());
            let (facts, was) = s.facts.start(irs);
            s.was = was.len();
            apply(
                &mut s.engine,
                &[facts, was.into_iter().map(Into::into).collect()].concat(),
                &[] as &[&str],
            )?;
        }
        Ok(s)
    }

    /// One-shot check: streams facts directly from each language linker into the engine and
    /// releases each revision before reading the next.
    pub fn check_once(
        rules: RuleSet,
        root: &Path,
        base: Option<&str>,
        facts_paths: &[PathBuf],
        scip_paths: &[PathBuf],
        examples: bool,
    ) -> Result<Outcome, String> {
        let (now, base_pat, _) = patterns(&rules, examples);
        let head_want = Want::from_predicates(
            rules
                .used
                .keys()
                .map(String::as_str)
                .chain(examples.then_some("def")),
        );
        let base_want = Want::from_predicates(rules.used_base.keys().map(String::as_str));
        let mut engine = Engine::new(&rules.text)?;
        let mut missing_externals: Vec<String> = rules.external_used.iter().cloned().collect();
        let mut external_warnings = vec![];
        if let Some(rev) = base {
            let b = source::from_git(root, rev, &rules.exclude)?;
            let base_irs = crate::program::parse_all(b.into_iter().collect(), base_want);
            facts::stage_into(base_irs, &base_pat, true, &mut engine)?;
        }
        if !facts_paths.is_empty() || !scip_paths.is_empty() {
            let ext = load_external(root, facts_paths, scip_paths, &rules.external)?;
            missing_externals = rules
                .external_used
                .iter()
                .filter(|p| !ext.provided.contains(p))
                .cloned()
                .collect();
            external_warnings = ext.warnings;
            let mut buf = vec![];
            for f in &ext.facts {
                engine.stage(f, true, &mut buf)?;
            }
        }
        let (broken, parse, link) =
            Self::stage_head(root, &rules.exclude, head_want, &now, &mut engine)?;
        let t = Instant::now();
        let n_facts = engine.source_fact_count();
        engine.commit();
        let rules_t = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let empty = Files::new();
        let mut out = read(&engine, broken, root, &empty, base, None, examples);
        out.n_facts = n_facts;
        out.missing_externals = missing_externals;
        out.external_warnings = external_warnings;
        out.timings = vec![
            ("parse", parse),
            ("facts", link),
            ("rules", rules_t),
            ("read", t.elapsed().as_secs_f64()),
        ];
        std::mem::forget(engine);
        Ok(out)
    }

    fn stage_head(
        root: &Path,
        exclude: &[String],
        head_want: Want,
        now: &Patterns,
        engine: &mut Engine,
    ) -> Result<(Vec<String>, f64, f64), String> {
        let t = Instant::now();
        let stamps = source::stamps(root, exclude);
        let files: Vec<(String, Vec<u8>)> = stamps
            .keys()
            .map(|p| (p.clone(), source::read(root, p)))
            .collect();
        if files.len() >= 256 {
            return facts::stage_streamed(files, head_want, now, false, engine);
        }
        let irs = crate::program::parse_all(files, head_want);
        let parse = t.elapsed().as_secs_f64();
        let broken: Vec<String> = irs
            .iter()
            .filter_map(|ir| ir.error.as_ref().map(|e| format!("{}: {e}", ir.path)))
            .collect();
        let tl = Instant::now();
        facts::stage_into(irs, now, false, engine)?;
        Ok((broken, parse, tl.elapsed().as_secs_f64()))
    }

    /// Check these files, given rather than read from the working tree.
    pub fn check_files(&mut self, files: Files, examples: bool) -> Result<Outcome, String> {
        let t = Instant::now();
        let irs = self
            .program
            .irs(files.iter().map(|(p, c)| (p.clone(), c.clone())).collect());
        let parse = t.elapsed().as_secs_f64();
        self.files = files;
        self.finish(irs, parse, examples)
    }

    pub fn check(&mut self, examples: bool) -> Result<Outcome, String> {
        let t = Instant::now();
        let stamps = source::stamps(&self.root, &self.exclude);
        let mut manifest_changed = false;
        let mut changed = vec![];
        for (p, s) in &stamps {
            if self.stamps.get(p) == Some(s) {
                continue;
            }
            let bytes = source::read(&self.root, p);
            if crate::program::is_manifest(p) {
                self.manifests.insert(p.clone(), bytes);
                manifest_changed = true;
            } else {
                changed.push((p.clone(), bytes));
            }
        }
        self.manifests.retain(|p, _| stamps.contains_key(p));
        if manifest_changed {
            // A changed Cargo.toml or go.mod can rename existing modules.
            for p in stamps.keys() {
                if !crate::program::is_manifest(p) && !changed.iter().any(|(cp, _)| cp == p) {
                    changed.push((p.clone(), source::read(&self.root, p)));
                }
            }
        }
        self.stamps = stamps;
        let present: Vec<String> = self.stamps.keys().cloned().collect();
        let manifests_data: Vec<(String, Vec<u8>)> = self
            .manifests
            .iter()
            .map(|(p, b)| (p.clone(), b.clone()))
            .collect();
        let irs = self
            .program
            .irs_incremental(&present, changed, &manifests_data);
        self.finish(irs, t.elapsed().as_secs_f64(), examples)
    }

    fn finish(
        &mut self,
        irs: Vec<std::rc::Rc<grasp_ir::Ir>>,
        parse: f64,
        examples: bool,
    ) -> Result<Outcome, String> {
        let t = Instant::now();
        let broken: Vec<String> = irs
            .iter()
            .filter_map(|ir| ir.error.as_ref().map(|e| format!("{}: {e}", ir.path)))
            .collect();
        if !broken.is_empty()
            && let Some(last) = &self.last
        {
            let mut out = Outcome {
                meta: last.meta.clone(),
                advice: last.advice.clone(),
                scope: last.scope.clone(),
                ..Default::default()
            };
            out.parse_errors = broken;
            out.timings = vec![("parse", parse)];
            return Ok(out);
        }
        let (add, remove) = self.facts.update(irs);
        let link = t.elapsed().as_secs_f64();
        let t = Instant::now();
        if !add.is_empty() || !remove.is_empty() || self.last.is_none() {
            apply(&mut self.engine, &add, &remove)?;
        }
        let rules = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let mut out = read(
            &self.engine,
            broken,
            &self.root,
            &self.files,
            self.base_rev.as_deref(),
            self.base_files.as_ref(),
            examples,
        );
        out.n_facts = self.facts.count_len() + self.was + self.external_facts.len();
        out.missing_externals = self.missing_externals.clone();
        out.external_warnings = self.external_warnings.clone();
        out.timings = vec![
            ("parse", parse),
            ("facts", link),
            ("rules", rules),
            ("read", t.elapsed().as_secs_f64()),
        ];
        self.last = Some(out.clone());
        Ok(out)
    }

    pub fn files(&self) -> &Files {
        &self.files
    }

    pub fn explain(&mut self) -> String {
        self.engine.explain()
    }
}
