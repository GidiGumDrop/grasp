//! Facts + rules -> a verdict per rule: pass, violation, unknown or vacuous.

use crate::external::ExternalData;
use crate::facts::{self, Facts, Patterns};
pub use crate::outcome::{Finding, Meta, Outcome};
use crate::outcome::{Texts, read};
use crate::program::{Manifests, Program};
use crate::reads::{Uses, about_change, with_base};
use crate::rules::RuleSet;
use crate::source::{self, Files, Stamp};
use grasp_engine::Engine;
use grasp_ir::Want;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// What the rules read, now and in the base revision. Every `def` is among it, for `grasp spec`
/// to find where compliant code is.
fn patterns(rules: &RuleSet) -> (Patterns, Patterns, Want) {
    let mut now = rules.used.clone();
    now.insert("def".into(), [vec![None; 4]].into());
    let preds = now.keys().chain(rules.used_base.keys());
    let want = Want::from_predicates(preds.map(String::as_str));
    (tests(&now), tests(&rules.used_base), want)
}

/// What to test facts for `uses` with.
pub(crate) fn tests(uses: &Uses) -> Patterns {
    let each = uses
        .iter()
        .flat_map(|(p, all)| all.iter().map(move |a| (p.as_str(), a.clone())));
    facts::patterns(each)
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
    /// What those said when the files were last read.
    names: Manifests,
    base_rev: Option<String>,
    files: Files,
    base_files: Option<Files>,
    was: usize,
    external_facts: Vec<String>,
    missing_externals: Vec<String>,
    external_warnings: Vec<String>,
    last: Option<Outcome>,
}

pub(crate) fn load_external(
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
        let (now, base, want) = patterns(&rules);
        let mut s = Session {
            root: root.to_path_buf(),
            exclude: rules.exclude.clone(),
            program: Program::with_want(want),
            facts: Facts::new(now, base),
            engine: Engine::from_rules(with_base(&rules.parsed, base_files.is_some()))?,
            rules,
            stamps: BTreeMap::new(),
            manifests: BTreeMap::new(),
            names: Manifests::default(),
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
        let mut changed = vec![];
        for (p, s) in &stamps {
            if self.stamps.get(p) == Some(s) {
                continue;
            }
            let bytes = source::read(&self.root, p);
            if crate::program::is_manifest(p) {
                self.manifests.insert(p.clone(), bytes);
            } else {
                changed.push((p.clone(), bytes));
            }
        }
        self.manifests.retain(|p, _| stamps.contains_key(p));
        let manifests: Vec<(String, Vec<u8>)> = self
            .manifests
            .iter()
            .map(|(p, b)| (p.clone(), b.clone()))
            .collect();
        let names = Manifests::from_files(&manifests, stamps.keys().map(String::as_str));
        if names != self.names {
            // Files that did not change may be other modules now.
            let read: BTreeSet<String> = changed.iter().map(|(p, _)| p.clone()).collect();
            for p in stamps.keys() {
                if !crate::program::is_manifest(p) && !read.contains(p) {
                    changed.push((p.clone(), source::read(&self.root, p)));
                }
            }
        }
        self.stamps = stamps;
        let present: Vec<String> = self.stamps.keys().cloned().collect();
        let irs = self.program.irs_incremental(&present, changed, &names);
        self.names = names;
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
                about_change: last.about_change.clone(),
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
        let mut out = read(&self.engine, broken, examples);
        out.quote(&Texts {
            root: &self.root,
            files: &self.files,
            disk: true,
            base: self.base_files.as_ref(),
            revs: self.base_rev.as_deref().into_iter().collect(),
        });
        out.n_facts = self.facts.count_len() + self.was + self.external_facts.len();
        out.missing_externals = self.missing_externals.clone();
        out.external_warnings = self.external_warnings.clone();
        out.about_change = about_change(&self.rules.parsed);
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

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn explain(&mut self) -> String {
        self.engine.explain()
    }
}
