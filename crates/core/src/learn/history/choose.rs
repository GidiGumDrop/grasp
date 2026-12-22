//! Which of the corrections a history shows are worth a rule, and what the rule should say.

use super::mine::{Fix, Mined, Today};
use super::{Backtest, Habit, Instead, Place, Suggestion, example, rule};
use std::collections::{BTreeMap, BTreeSet};

/// Commits that have to agree on what comes instead.
const AGREE: usize = 2;
/// Commits that have to correct something for a rule that cannot say what comes instead.
const REPEATED: usize = 3;
/// Places that have to be corrected.
const PLACES: usize = 3;
/// Where something is still done in more modules than this, it is not confined to them.
const FEW: usize = 3;
/// More rules than this at a time would take long to test, and nobody reads them.
const MOST: usize = 40;

/// Whether the places in evidence are enough for a rule.
pub(super) fn is_enough(places: &[Place], instead: bool) -> bool {
    let commits: BTreeSet<usize> = places.iter().map(|p| p.commit).collect();
    let need = if instead { AGREE } else { REPEATED };
    commits.len() >= need && places.len() >= PLACES
}

/// Whether what is left `today` is little beside what was corrected, so that it was not
/// just done differently now and then.
pub(super) fn is_settled(today: usize, places: usize) -> bool {
    today * 2 <= places
}

/// Whether `name` is `outer` or something in it.
pub(super) fn is_in(name: &str, outer: &str) -> bool {
    let rest = name.strip_prefix(outer);
    rest.is_some_and(|r| r.is_empty() || r.starts_with(['.', '/']))
}

/// `get` of `requests.get`.
fn last(name: &str) -> &str {
    name.rsplit(['.', '/']).next().unwrap_or(name)
}

impl Today {
    fn is_own(&self, name: &str) -> bool {
        self.own.iter().any(|m| is_in(name, m))
    }

    fn does(&self, module: &str, habit: &Habit) -> bool {
        let users = self.users.get(habit);
        users.is_some_and(|all| all.iter().any(|m| m == module))
    }

    /// Whether what came instead is still there.
    fn has(&self, instead: &Instead) -> bool {
        match instead {
            Instead::Module(m) => self.own.contains(m),
            // Of the codebase itself, the module says it better.
            Instead::Package(p) => {
                let own = self.own.iter().any(|m| is_in(m, p));
                !own && self.users.contains_key(&Habit::Import(p.clone()))
            }
            Instead::Call(c) => {
                self.defined.contains(c) || self.users.contains_key(&Habit::Call(c.clone()))
            }
        }
    }
}

/// In which commits and at how many places something came instead, and how far from what it
/// replaced, in lines.
#[derive(Default)]
struct Support {
    commits: BTreeSet<usize>,
    places: usize,
    far: u64,
}

/// What came instead of `habit` in most places, if they agree.
fn instead<'f>(fixes: &'f [Fix], habit: &Habit, today: &Today) -> Option<&'f Instead> {
    let was = match habit {
        Habit::Call(x) | Habit::Import(x) | Habit::Member(_, x) => x,
        Habit::Without(..) => return None,
    };
    let mut by: BTreeMap<&Instead, Support> = BTreeMap::new();
    for f in fixes {
        for (what, at) in &f.gained {
            let of = by.entry(what).or_default();
            of.commits.insert(f.place.commit);
            of.places += 1;
            of.far += at.line.abs_diff(f.place.before.line);
        }
    }
    let agreed = by.into_iter().filter(|(what, of)| {
        // Any function may have come to call one of these.
        let telling = !what.name().starts_with("builtins.");
        let most = of.places * 5 >= fixes.len() * 3;
        telling && of.commits.len() >= AGREE && most && today.has(what)
    });
    let best = agreed.max_by_key(|(what, of)| {
        // Where it is still done is what the others go through now.
        let wraps = home(fixes, what).is_some_and(|m| today.does(&m, habit));
        // A call says more than the module it is from.
        let exact = !matches!(what, Instead::Module(_));
        let alike = exact && last(what.name()) == last(was);
        let near = std::cmp::Reverse((of.far, *what));
        (of.commits.len(), of.places, wraps, exact, alike, near)
    });
    best.map(|(what, _)| what)
}

/// The module of the codebase that `instead` is in.
fn home(fixes: &[Fix], instead: &Instead) -> Option<String> {
    let name = match instead {
        Instead::Module(m) => return Some(m.clone()),
        Instead::Package(_) => return None,
        Instead::Call(name) => name,
    };
    let gained = fixes.iter().flat_map(|f| &f.gained);
    let modules = gained.filter_map(|(what, _)| match what {
        Instead::Module(m) if is_in(name, m) => Some(m),
        _ => None,
    });
    modules.max_by_key(|m| m.len()).cloned()
}

/// The modules that may go on doing `habit`, or None when too many do.
fn allowed(
    habit: &Habit,
    fixes: &[Fix],
    what: Option<&Instead>,
    today: &Today,
) -> Option<Vec<String>> {
    if let Some(what) = what {
        let home = home(fixes, what).filter(|m| today.does(m, habit));
        return Some(home.into_iter().collect());
    }
    if matches!(habit, Habit::Without(..)) {
        return Some(vec![]);
    }
    let users = today.users.get(habit).into_iter().flatten();
    let users: BTreeSet<&String> = users.collect();
    // Where it was corrected before is not where it belongs.
    let corrected = |m: &String| fixes.iter().any(|f| f.place.module == *m);
    let fits = users.len() <= FEW && !users.iter().any(|m| corrected(m));
    fits.then(|| users.into_iter().cloned().collect())
}

/// Whether a rule about `habit` has something to guard: not a function of the codebase that is
/// gone, nor an argument that no call can do without.
fn is_possible(habit: &Habit, mined: &Mined) -> bool {
    let today = &mined.today;
    let there = |f: &String| {
        let own = mined.own_was.contains(f) || today.is_own(f);
        !own || today.defined.contains(f)
    };
    match habit {
        Habit::Call(f) => there(f),
        Habit::Member(..) => true,
        Habit::Import(p) => !today.own.iter().any(|m| is_in(m, p)),
        Habit::Without(f, a) => there(f) && !today.required.contains(&(f.clone(), a.clone())),
    }
}

/// How often `habit` is still there, besides where it may be. Where nothing came instead, any call
/// of that name may be one that resolves to something else by now.
fn left(habit: &Habit, explained: bool, only_in: &[String], today: &Today) -> usize {
    let users = match habit {
        Habit::Call(x) if !explained => today.named.get(last(x)),
        _ => today.users.get(habit),
    };
    let users = users.into_iter().flatten();
    let outside = |m: &&String| !only_in.iter().any(|a| is_in(m, a));
    users.filter(outside).count()
}

fn candidate(lang: &str, habit: &Habit, fixes: &[Fix], mined: &Mined) -> Option<Suggestion> {
    let places = || fixes.iter().map(|f| f.place.clone());
    let all: Vec<Place> = places().collect();
    if !is_enough(&all, true) || !is_possible(habit, mined) {
        return None;
    }
    let what = instead(fixes, habit, &mined.today);
    let explained = what.is_some() || matches!(habit, Habit::Without(..));
    let only_in = allowed(habit, fixes, what, &mined.today)?;
    if !is_enough(&all, explained)
        || !is_settled(left(habit, explained, &only_in, &mined.today), all.len())
    {
        return None;
    }
    let after = |f: &Fix| {
        let gained = f.gained.iter().find(|(w, _)| Some(w) == what);
        gained.map(|(_, line)| line.clone())
    };
    let places = fixes.iter().map(|f| Place {
        after: f.place.after.clone().or_else(|| after(f)),
        ..f.place.clone()
    });
    Some(Suggestion {
        id: String::new(),
        lang: lang.into(),
        habit: habit.clone(),
        instead: what.cloned(),
        only_in,
        places: places.collect(),
        examples: vec![],
        backtest: Backtest::default(),
    })
}

/// The rules that the corrections speak for, each with a name of its own and with examples that
/// it tells apart.
pub(super) fn candidates(mined: &Mined) -> Vec<Suggestion> {
    let each = mined.fixes.iter();
    let mut all: Vec<Suggestion> = each
        .filter_map(|((lang, habit), fixes)| candidate(lang, habit, fixes, mined))
        .collect();
    all.sort_by_key(|s| std::cmp::Reverse((s.commits().len(), s.places.len())));
    let mut taken = BTreeSet::new();
    let mut out = vec![];
    for mut s in all {
        s.id = rule::name(&s, &taken);
        if let Some(examples) = example::examples(&s) {
            s.examples = examples;
            taken.insert(s.id.clone());
            out.push(s);
        }
        if out.len() == MOST {
            break;
        }
    }
    out
}

/// Whether `other` says all that `s` does.
fn covers(other: &Suggestion, s: &Suggestion) -> bool {
    if other.lang != s.lang || matches!(s.habit, Habit::Without(..)) {
        return false;
    }
    if let (Habit::Import(package), Habit::Call(call)) = (&other.habit, &s.habit)
        && is_in(call, package)
    {
        return true;
    }
    let at = |s: &Suggestion| -> BTreeSet<(usize, String)> {
        let each = s.places.iter().map(|p| (p.commit, p.owner.clone()));
        each.collect()
    };
    // What only ever went along with something else that was replaced.
    let along = s.instead.is_none() && other.instead.is_some();
    let same = s.instead.is_some() && s.instead == other.instead;
    let kind = std::mem::discriminant(&s.habit) == std::mem::discriminant(&other.habit);
    kind && (along || same && s.places.len() < other.places.len()) && at(s).is_subset(&at(other))
}

/// Leave out what another suggestion covers.
pub(super) fn without_repeats(all: Vec<Suggestion>) -> Vec<Suggestion> {
    let repeated: BTreeSet<String> = all
        .iter()
        .filter(|s| all.iter().any(|o| o.id != s.id && covers(o, s)))
        .map(|s| s.id.clone())
        .collect();
    let mut out: Vec<Suggestion> = all
        .into_iter()
        .filter(|s| !repeated.contains(&s.id))
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse((s.is_error(), s.commits().len(), s.places.len())));
    out
}
