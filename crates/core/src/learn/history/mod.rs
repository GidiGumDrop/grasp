//! `grasp learn --history`: what a team keeps correcting, as rules. The commits show which calls and
//! imports were taken out again and again, what came in their place, and which argument was
//! forgotten. Each rule this suggests has flagged those places when it is run on that history, and
//! leaves alone what is there now. Nothing is written unless a rule is accepted by its name.

mod backtest;
mod choose;
mod example;
mod mine;
mod rule;
mod show;

use crate::history::Commit;
use crate::learn::example::Example;
use std::path::Path;

pub use backtest::Backtest;
pub use show::run;

/// What code did that was corrected.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Habit {
    /// Calling this, by what it resolves to.
    Call(String),
    /// Calling this on that global: `log` on `console`.
    Member(String, String),
    /// Importing this package.
    Import(String),
    /// Calling this without that argument.
    Without(String, String),
}

/// What came instead.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Instead {
    /// A call of this.
    Call(String),
    /// Calls or an import of what is in this module of the codebase.
    Module(String),
    Package(String),
}

impl Instead {
    pub fn name(&self) -> &str {
        match self {
            Instead::Call(x) | Instead::Module(x) | Instead::Package(x) => x,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Line {
    pub path: String,
    pub line: i64,
}

/// One place that a commit corrected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Which of the commits looked at; the newest is 0.
    pub commit: usize,
    /// The function or module it is in.
    pub owner: String,
    pub module: String,
    /// Where it was in the commit before.
    pub before: Line,
    /// Where what replaced it is.
    pub after: Option<Line>,
}

#[derive(Debug)]
pub struct Suggestion {
    /// What the rule is called.
    pub id: String,
    pub lang: String,
    pub habit: Habit,
    pub instead: Option<Instead>,
    /// The modules that may go on.
    pub only_in: Vec<String>,
    /// The newest first.
    pub places: Vec<Place>,
    pub examples: Vec<Example>,
    pub backtest: Backtest,
}

impl Suggestion {
    /// The commits that corrected it, the newest first.
    pub fn commits(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.places.iter().map(|p| p.commit).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Whether the corrections say what to do, and not only what not to.
    pub fn is_explained(&self) -> bool {
        self.instead.is_some() || matches!(self.habit, Habit::Without(..))
    }

    /// Whether the rule can fail a check: only if it says what to do and nothing breaks it today.
    pub fn is_error(&self) -> bool {
        self.is_explained() && self.backtest.today.is_empty()
    }
}

/// What the history suggests.
pub struct Lessons {
    /// Those looked at, the newest first, and then the one before them.
    pub commits: Vec<Commit>,
    /// The best supported first.
    pub suggestions: Vec<Suggestion>,
}

/// Learn from the last `commits` commits at `root`, without the paths in `exclude`.
pub fn lessons(root: &Path, commits: usize, exclude: &[String]) -> Result<Lessons, String> {
    let mined = mine::mine(root, commits, exclude)?;
    let candidates = choose::candidates(&mined);
    let suggestions = backtest::run(root, &mined.commits, exclude, candidates)?;
    Ok(Lessons {
        suggestions: choose::without_repeats(suggestions),
        commits: mined.commits,
    })
}
