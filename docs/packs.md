# Packs from elsewhere

`grasp init` installs the packs that are part of grasp. `grasp pack` adds rules that others wrote: from
the [community catalog](../community/README.md), from any Git repository, or from a directory.

```bash
grasp pack search django                       # look through the catalog
grasp pack add django                          # from the catalog
grasp pack add https://github.com/acme/rules --dir packs/api --rev v1.2.0
grasp pack add git@github.com:acme/rules.git --dir packs/api
grasp pack add ../shared-rules/api             # a directory
grasp pack list                                # what is installed, from where, and what was edited
grasp pack update                              # all of them
grasp pack update api --rev v1.3.0             # one, to another revision
```

The rules directory has to be there: run `grasp init` first, or pass `--rules DIR`.

## What is installed

| Path | What it is |
|---|---|
| `.grasp/packs/NAME/` | the rules, the manifest, and the README, LICENSE and NOTICE if there are any |
| `.grasp/fixtures/NAME-*/` | the examples, where `grasp test` runs them with yours |
| `.grasp/packs.lock.json` | where each pack is from, and the checksums |

Commit all three. Nothing is fetched afterwards: `check`, `spec` and `test` read these files, and only
`pack add` and `pack update` use the network.

To turn off one rule of a pack, write `off("NAME-rule").` in `.grasp/settings.lp`. To remove a pack, delete
`.grasp/packs/NAME/`, its directories in `.grasp/fixtures/`, and its entry in the lock file.

## Pinned

The lock file has, for every pack, the whole commit it came from, a SHA-256 checksum of all of it, and
one of each file. `--rev` takes a branch, a tag or a whole commit. Without it the default branch is
used, and the commit it is at is what gets pinned.

`--sha256 HEX` refuses a pack with another checksum. For packs from the catalog this always happens: the
catalog has the checksum, so neither a tag that was moved nor a repository that was taken over can put
other rules in their place.

`grasp pack update` goes to:

- what the catalog of this grasp lists, for a pack from the catalog;
- the newest commit of the branch, for one added with a branch or without `--rev`. A tag or a commit
  stays what it is, until you pass another `--rev`;
- what the directory has now, for one from a directory.

With `--catalog FILE`, `search`, `add` and `update` use a list of your own instead of grasp's. It looks
like [community/catalog.json](../community/catalog.json), and every entry needs `rev`, a whole commit.

## Your changes are safe

An update compares each file three ways: as it was installed, as it is now, and as the new version has
it.

| You changed it | The new version did | What happens |
|---|---|---|
| no | yes | it is updated, or removed |
| yes | no | it stays as you have it, and you are told |
| yes | yes | nothing in the whole pack is changed, and the files are listed |

`--force` gives your changes up. A file of yours that is where a new one has to go counts as changed. If
writing fails halfway, what was written is undone.

## What is checked before anything is written

- **It is data.** Nothing in a pack is run. A repository is fetched over `https`, `ssh` or `file` and
  never checked out, so its hooks, filters and submodules take no part. The code in examples is parsed,
  as `grasp check` does with yours.
- **Paths.** Only the manifest, `*.lp`, README, LICENSE, NOTICE and `fixtures/` are read. Links, hidden
  files in `fixtures/`, `..`, odd characters, and names that differ only in capitals are refused, as
  are more than 1000 files, 256 KiB in one or 4 MiB together. Nothing is written through a link.
- **The manifest**, and that this version of grasp is one the pack is for.
- **The rules** are valid, by themselves and together with yours, and no statement is nested so deep that
  reading it would fail.
- **Its own rules only.** A pack cannot use `exclude` or `off`, say anything about a rule that is not its
  own, or define a predicate that is not named after it. It cannot change what your rules find.
- **The examples.** Each rule has a good and a bad one, all of them parse, and the rules tell them apart.

What is left to you is to read it. `grasp spec` shows the text of rules to agents, which act on it, so
the text of a pack is an instruction from whoever wrote it. Hidden characters are refused; a bad
instruction in plain words is not. A rule can also be slow. If you use `grasp lock`, run it again after
adding or updating a pack.

Git uses your own configuration, for credentials and proxies. An address with a password in it is
refused, because it would end up in the lock file.

## What a pack is

A directory, at the root of a repository or anywhere in one:

```
grasp-pack.json
api.lp                                       # any number of .lp files, not in subdirectories
README.md
fixtures/api-no-raw-errors/bad-returned/app/views.py
fixtures/api-no-raw-errors/good-wrapped/app/views.py
```

Examples work as those in `.grasp/fixtures/`: `good-*` must pass, `bad-*` must be found, `unknown-*` must be
undecided, and a rule about change has `base/` and `head/` in its example.

`grasp-pack.json`, all of it required, with no other keys:

```json
{
  "format": 1,
  "name": "api",
  "version": "1.2.0",
  "summary": "how our services answer requests",
  "license": "Apache-2.0",
  "languages": ["python"],
  "grasp": ">=0.9.0, <0.10.0"
}
```

| Key | Meaning |
|---|---|
| `format` | the format of this file: 1 |
| `name` | small letters, digits and single hyphens; not the name of one of grasp's own packs |
| `version` | `MAJOR.MINOR.PATCH` |
| `summary`, `license` | one line each |
| `languages` | some of `python`, `typescript`, `rust` and `go` |
| `grasp` | the versions it works with: `>=` and `<`, separated by commas |

In the pack `api`, rules are called `api-something`, and predicates that it defines `api_something`; in
`my-api` they are `my-api-something` and `my_api_something`. A pack stands alone: it cannot use predicates
of other files, those that `grasp init` installs included.

`grasp test --rules DIR` runs a pack's examples while you write it. To try all the checks,
`grasp pack add ./DIR --rules "$(mktemp -d)"`.

To share one with everybody, see [community/CONTRIBUTING.md](../community/CONTRIBUTING.md).
