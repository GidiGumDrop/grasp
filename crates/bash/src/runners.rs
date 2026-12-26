//! Commands that run another command: `sudo rm x` runs `rm`, and a rule about `rm` has to see it.

/// What of a command's words is run in turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    Nothing,
    /// The command is made of these words, from the first up to the second.
    Words(usize, usize),
    /// This word is a script.
    Text(usize),
    /// This word names a file that is one.
    File(usize),
}

impl Runs {
    /// Whether word `i` belongs to the command that is run: `-r` in `sudo rm -r x` is no option
    /// of `sudo`.
    pub fn has(self, i: usize) -> bool {
        match self {
            Runs::Nothing => false,
            Runs::Words(from, to) => (from..to).contains(&i),
            Runs::Text(from) | Runs::File(from) => i >= from,
        }
    }
}

/// How the words before the command it runs are read.
struct Runner {
    name: &'static str,
    /// Options that take the next word, by their letter and in full.
    letters: &'static str,
    long: &'static [&'static str],
    /// How many words of its own come before the command.
    own: usize,
    /// Whether `x=1` may stand before the command.
    sets: bool,
}

const fn runner(name: &'static str, letters: &'static str, own: usize) -> Runner {
    Runner {
        name,
        letters,
        long: &[],
        own,
        sets: false,
    }
}

const RUNNERS: [Runner; 24] = [
    Runner {
        sets: true,
        long: &[
            "--user", "--group", "--host", "--prompt", "--chdir", "--chroot", "--role", "--type",
        ],
        ..runner("sudo", "ughpCDRTrtU", 0)
    },
    Runner {
        sets: true,
        long: &["--unset", "--chdir"],
        ..runner("env", "uC", 0)
    },
    runner("doas", "uC", 0),
    runner("command", "", 0),
    runner("builtin", "", 0),
    runner("exec", "a", 0),
    runner("nohup", "", 0),
    Runner {
        long: &["--adjustment"],
        ..runner("nice", "n", 0)
    },
    Runner {
        long: &["--class", "--classdata"],
        ..runner("ionice", "cn", 0)
    },
    runner("setsid", "", 0),
    runner("stdbuf", "ioe", 0),
    Runner {
        long: &["--signal", "--kill-after"],
        ..runner("timeout", "ks", 1)
    },
    runner("gtimeout", "ks", 1),
    Runner {
        long: &[
            "--max-args",
            "--max-procs",
            "--delimiter",
            "--max-lines",
            "--arg-file",
        ],
        ..runner("xargs", "InPLdasE", 0)
    },
    runner("chroot", "", 1),
    runner("gosu", "", 1),
    runner("su-exec", "", 1),
    runner("watch", "n", 0),
    runner("chronic", "", 0),
    runner("caffeinate", "tw", 0),
    runner("catchsegv", "", 0),
    runner("fakeroot", "", 0),
    runner("unbuffer", "", 0),
    // Of the test runner Bats.
    runner("run", "", 0),
];

const SHELLS: [&str; 6] = ["bash", "sh", "dash", "ksh", "zsh", "ash"];

fn sets_variable(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
    })
}

/// What the command called `name` runs, whose words are `words`, its name first.
pub fn runs(name: &str, words: &[String]) -> Runs {
    let file = |i: usize| match i < words.len() {
        true => Runs::File(i),
        false => Runs::Nothing,
    };
    if SHELLS.contains(&name) {
        let mut i = 1;
        while let Some(option) = words.get(i).filter(|w| w.starts_with(['-', '+'])) {
            i += 1;
            if !option.starts_with("--") && option.contains('c') {
                return if i < words.len() {
                    Runs::Text(i)
                } else {
                    Runs::Nothing
                };
            }
            i += usize::from(matches!(
                &option[..],
                "-o" | "-O" | "+o" | "+O" | "--rcfile"
            ));
        }
        return file(i);
    }
    match name {
        "find" => {
            let runs = |w: &String| matches!(&w[..], "-exec" | "-execdir" | "-ok" | "-okdir");
            let Some(from) = words.iter().position(runs).map(|i| i + 1) else {
                return Runs::Nothing;
            };
            let rest = words[from..].iter();
            let len = rest.take_while(|w| !matches!(&w[..], ";" | "+")).count();
            return match len {
                0 => Runs::Nothing,
                _ => Runs::Words(from, from + len),
            };
        }
        "eval" if words.len() == 2 => return Runs::Text(1),
        "trap" if words.len() > 2 && !words[1].starts_with('-') => return Runs::Text(1),
        "su" | "flock" => {
            let at = words.iter().position(|w| w == "-c" || w == "--command");
            return match at {
                Some(i) if i + 1 < words.len() => Runs::Text(i + 1),
                _ => Runs::Nothing,
            };
        }
        // Only asks what the word is.
        "command" if words.get(1).is_some_and(|w| w == "-v" || w == "-V") => {
            return Runs::Nothing;
        }
        _ => {}
    }
    let Some(r) = RUNNERS.iter().find(|r| r.name == name) else {
        return Runs::Nothing;
    };
    match command_after(r, words) {
        i if i < words.len() => Runs::Words(i, words.len()),
        _ => Runs::Nothing,
    }
}

/// Where the command begins that `r` runs.
fn command_after(r: &Runner, words: &[String]) -> usize {
    let (mut i, mut own) = (1, r.own);
    while let Some(word) = words.get(i) {
        i += 1;
        if word == "--" {
            return i + own;
        }
        if word.starts_with("--") {
            i += usize::from(r.long.contains(&&word[..]));
        } else if let Some(letters) = word.strip_prefix('-').filter(|w| !w.is_empty()) {
            // The value of an option may follow its letter right away: `-n1`.
            let takes = letters.find(|c| r.letters.contains(c));
            i += usize::from(takes.is_some_and(|at| at + 1 == letters.len()));
        } else if r.sets && sets_variable(word) {
            continue;
        } else if own > 0 {
            own -= 1;
        } else {
            return i - 1;
        }
    }
    words.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_found_behind_options() {
        for (line, want) in [
            ("sudo rm x", Runs::Words(1, 3)),
            ("sudo -u me -E A=1 rm x", Runs::Words(5, 7)),
            ("sudo --user me rm", Runs::Words(3, 4)),
            ("sudo --user=me rm", Runs::Words(2, 3)),
            ("sudo -v", Runs::Nothing),
            ("env -i PATH=/bin sh", Runs::Words(3, 4)),
            ("env", Runs::Nothing),
            ("timeout -k 5 10 make all", Runs::Words(4, 6)),
            ("xargs -0 -n1 -P 4 rm -f", Runs::Words(5, 7)),
            ("xargs -r", Runs::Nothing),
            ("command -v git", Runs::Nothing),
            ("command git status", Runs::Words(1, 3)),
            ("find . -name x -exec rm -f {} ;", Runs::Words(5, 8)),
            ("find . -exec rm {} +", Runs::Words(3, 5)),
            ("find . -delete", Runs::Nothing),
            ("bash -euc script name", Runs::Text(2)),
            ("bash -x -o pipefail run.sh a", Runs::File(4)),
            ("bash", Runs::Nothing),
            ("trap cleanup EXIT", Runs::Text(1)),
            ("trap - EXIT", Runs::Nothing),
            ("ls -l", Runs::Nothing),
        ] {
            let words: Vec<String> = line.split(' ').map(String::from).collect();
            assert_eq!(runs(&words[0], &words), want, "{line}");
        }
    }
}
