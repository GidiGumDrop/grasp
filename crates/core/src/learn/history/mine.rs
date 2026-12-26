//! What commits took out of code that stayed, and what they put there.

use super::{Habit, Instead, Line, Place};
use crate::history::{Commit, commits};
use crate::once::{Cache, Request, Table, ask};
use crate::rules::{self, RuleSet};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const CHANGES: &str = include_str!("changes.lp");
const TODAY: &str = include_str!("today.lp");

/// A function that gained more than this was rewritten, which tells nothing about one call.
const REWRITTEN: usize = 12;

/// One place, with all that its function or module gained in the same commit.
pub(super) struct Fix {
    pub place: Place,
    pub gained: Vec<(Instead, Line)>,
}

/// The code as it is now.
#[derive(Default)]
pub(super) struct Today {
    pub own: BTreeSet<String>,
    pub defined: BTreeSet<String>,
    /// Parameters that have to be passed.
    pub required: BTreeSet<(String, String)>,
    /// The modules that do something, each as often as it does.
    pub users: BTreeMap<Habit, Vec<String>>,
    /// The same for calls of anything with a name, whatever it resolves to.
    pub named: BTreeMap<String, Vec<String>>,
}

pub(super) struct Mined {
    pub commits: Vec<Commit>,
    /// What was corrected, by language.
    pub fixes: BTreeMap<(String, Habit), Vec<Fix>>,
    /// Functions and classes of the codebase itself that were no longer used somewhere.
    pub own_was: BTreeSet<String>,
    pub today: Today,
}

/// Where a look at the history keeps what the next commit can reuse, until it is done.
pub(super) struct Scratch<'a> {
    pub root: &'a Path,
    pub rules: &'a RuleSet,
    pub cache: Option<Cache>,
}

impl<'a> Scratch<'a> {
    pub fn new(root: &'a Path, rules: &'a RuleSet, name: &str) -> Scratch<'a> {
        let cache = Cache::find(root, root).map(|c| Cache {
            name: format!("{}-{name}", c.name),
            ..c
        });
        Scratch { root, rules, cache }
    }

    pub fn request(&self, head: &'a str, base: Option<&'a str>) -> Request<'a> {
        Request {
            root: self.root,
            head: Some(head),
            base,
            facts: &[],
            scip: &[],
            examples: false,
            cache: self.cache.clone(),
        }
    }

    fn ask(
        &self,
        head: &'a str,
        base: Option<&'a str>,
        what: &[(&str, usize)],
    ) -> Result<Vec<Table>, String> {
        let request = self.request(head, base);
        ask(self.rules, &request, what).or_else(|_| {
            // As for a check: a full disk must not stop it.
            let request = Request {
                cache: None,
                ..request
            };
            ask(self.rules, &request, what)
        })
    }
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        if let Some(cache) = &self.cache {
            cache.clear(self.rules);
        }
    }
}

/// The text by which rules leave out `globs`.
pub(super) fn left_out(globs: &[String]) -> (String, String) {
    let each = globs
        .iter()
        .map(|g| format!("exclude({}).\n", grasp_link::q(g)));
    ("exclude.lp".into(), each.collect())
}

fn questions(text: &str, exclude: &[String]) -> Result<RuleSet, String> {
    rules::validate(vec![("ask.lp".into(), text.into()), left_out(exclude)])
}

fn line(path: &str, line: &str) -> Line {
    Line {
        path: path.into(),
        line: line.parse().unwrap_or(0),
    }
}

/// Calling `what`, or `member` on it.
fn calling(what: &str, member: &str) -> Option<Habit> {
    match member {
        "" => Some(Habit::Call(what.into())),
        // A local variable has the name of its function before its own.
        _ if what.contains(['.', '/']) => None,
        _ => Some(Habit::Member(what.into(), member.into())),
    }
}

/// The answers about one commit.
struct Changes {
    dropped: Table,
    gained: Table,
    written_in: Table,
    unimported: Table,
    import_gained: Table,
    completed: Table,
    own_was: Table,
}

const ASKED: [(&str, usize); 7] = [
    ("dropped", 7),
    ("gained", 5),
    ("written_in", 2),
    ("unimported", 5),
    ("import_gained", 5),
    ("completed", 8),
    ("own_was", 1),
];

impl Changes {
    fn new(tables: Vec<Table>) -> Result<Changes, String> {
        let [
            dropped,
            gained,
            written_in,
            unimported,
            import_gained,
            completed,
            own_was,
        ] = tables
            .try_into()
            .map_err(|_| "a question was not answered".to_string())?;
        Ok(Changes {
            dropped,
            gained,
            written_in,
            unimported,
            import_gained,
            completed,
            own_was,
        })
    }

    /// What each function gained: the calls, and the modules those are from.
    fn calls_gained(&self) -> BTreeMap<&str, Vec<(Instead, Line)>> {
        let from: BTreeMap<&str, &str> = self.written_in.iter().map(|r| (&*r[0], &*r[1])).collect();
        let mut out: BTreeMap<&str, BTreeMap<Instead, Line>> = BTreeMap::new();
        for r in self.gained.iter().filter(|r| r[4].is_empty()) {
            let of = out.entry(&r[0]).or_default();
            let at = line(&r[1], &r[2]);
            if let Some(module) = from.get(&*r[3]) {
                of.entry(Instead::Module(module.to_string()))
                    .or_insert(at.clone());
            }
            of.entry(Instead::Call(r[3].clone())).or_insert(at);
        }
        let few = out.into_iter().filter(|(_, all)| all.len() <= REWRITTEN);
        few.map(|(o, all)| (o, all.into_iter().collect())).collect()
    }

    fn imports_gained(&self) -> BTreeMap<&str, Vec<(Instead, Line)>> {
        let mut out: BTreeMap<&str, Vec<(Instead, Line)>> = BTreeMap::new();
        for r in &self.import_gained {
            let name = r[3].clone();
            let what = match &*r[4] {
                "module" => Instead::Module(name),
                _ => Instead::Package(name),
            };
            let of = out.entry(&r[0]).or_default();
            of.push((what, line(&r[1], &r[2])));
        }
        out
    }
}

impl Mined {
    /// Note a place, once for each function or module.
    fn add(&mut self, lang: &str, habit: Habit, fix: Fix) {
        let known = self.fixes.entry((lang.into(), habit)).or_default();
        let same =
            |f: &Fix| (f.place.commit, &f.place.owner) == (fix.place.commit, &fix.place.owner);
        if !known.iter().any(same) {
            known.push(fix);
        }
    }

    /// Take in what commit `n` did.
    fn commit(&mut self, n: usize, c: &Changes) {
        let place = |owner: &str, module: &str, before: Line, after: Option<Line>| Place {
            commit: n,
            owner: owner.into(),
            module: module.into(),
            before,
            after,
        };
        let gained = c.calls_gained();
        for r in &c.dropped {
            if let Some(habit) = calling(&r[5], &r[6]) {
                let fix = Fix {
                    place: place(&r[0], &r[1], line(&r[3], &r[4]), None),
                    gained: gained.get(&*r[0]).cloned().unwrap_or_default(),
                };
                self.add(&r[2], habit, fix);
            }
        }
        let gained = c.imports_gained();
        for r in &c.unimported {
            let fix = Fix {
                place: place(&r[0], &r[0], line(&r[2], &r[3]), None),
                gained: gained.get(&*r[0]).cloned().unwrap_or_default(),
            };
            self.add(&r[1], Habit::Import(r[4].clone()), fix);
        }
        // Arguments without a name have a number for one.
        let named = |a: &str| a != "**" && a.parse::<usize>().is_err();
        for r in c.completed.iter().filter(|r| named(&r[7])) {
            let fix = Fix {
                place: place(&r[0], &r[1], line(&r[3], &r[4]), Some(line(&r[3], &r[5]))),
                gained: vec![],
            };
            self.add(&r[2], Habit::Without(r[6].clone(), r[7].clone()), fix);
        }
        self.own_was.extend(c.own_was.iter().map(|r| r[0].clone()));
    }
}

fn today(root: &Path, head: &str, exclude: &[String]) -> Result<Today, String> {
    let rules = questions(TODAY, exclude)?;
    let asked = [
        ("own", 1),
        ("defined", 1),
        ("required", 2),
        ("called_in", 6),
        ("imported_in", 4),
        ("named_in", 5),
    ];
    let tables = Scratch::new(root, &rules, "today").ask(head, None, &asked)?;
    let [own, defined, required, called, imported, named] = tables
        .try_into()
        .map_err(|_| "a question was not answered".to_string())?;
    let firsts = |t: Table| t.into_iter().filter_map(|r| r.into_iter().next()).collect();
    let mut out = Today {
        own: firsts(own),
        defined: firsts(defined),
        required: required
            .iter()
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect(),
        users: BTreeMap::new(),
        named: BTreeMap::new(),
    };
    for r in named {
        let by = out.named.entry(r[4].clone()).or_default();
        by.push(r[0].clone());
    }
    let calls = called
        .iter()
        .filter_map(|r| Some((calling(&r[4], &r[5])?, r[0].clone())));
    let imports = imported
        .iter()
        .map(|r| (Habit::Import(r[3].clone()), r[0].clone()));
    for (habit, module) in calls.chain(imports) {
        out.users.entry(habit).or_default().push(module);
    }
    Ok(out)
}

/// Look at the last `n` commits of the current branch.
pub(super) fn mine(root: &Path, n: usize, exclude: &[String]) -> Result<Mined, String> {
    let all = commits(root, n.saturating_add(1))?;
    let head = all.first().ok_or("there are no commits")?;
    let mut out = Mined {
        today: today(root, &head.hash, exclude)?,
        commits: vec![],
        fixes: BTreeMap::new(),
        own_was: BTreeSet::new(),
    };
    let rules = questions(CHANGES, exclude)?;
    let scratch = Scratch::new(root, &rules, "changes");
    let mut looked = all.len();
    for (i, pair) in all.windows(2).enumerate() {
        match scratch.ask(&pair[0].hash, Some(&pair[1].hash), &ASKED) {
            Ok(tables) => out.commit(i, &Changes::new(tables)?),
            Err(e) if i == 0 => return Err(e),
            // A history cut short by a shallow clone ends where its files do.
            Err(_) => {
                looked = i + 1;
                break;
            }
        }
    }
    out.commits = all.into_iter().take(looked).collect();
    Ok(out)
}
