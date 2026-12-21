//! Built-in starter rule packs installed via `grasp init --pack <name>`.
//!
//! Each pack is compiled into the binary and ships both its `.lp` rules and minimal
//! `good-*` / `bad-*` fixtures so `grasp test` passes right after `grasp init`.

use std::path::Path;

pub struct Pack {
    pub name: &'static str,
    pub summary: &'static str,
    pub langs: &'static str,
    pub rules_file: &'static str,
    pub rules: &'static str,
    /// `(relative_fixture_path, contents)` under `.grasp/fixtures/`.
    pub fixtures: &'static [(&'static str, &'static str)],
}

pub static PACKS: &[Pack] = &[
    Pack {
        name: "tests",
        summary: "Block deleted tests, added skips, reduced assertions, and assert-less tests",
        langs: "all",
        rules_file: "tests.lp",
        rules: include_str!("../packs/tests.lp"),
        fixtures: &[
            (
                "no-deleted-tests/good-kept/base/app_test.py",
                "def test_ok():\n    assert 1 == 1\n",
            ),
            (
                "no-deleted-tests/good-kept/head/app_test.py",
                "def test_ok():\n    assert 1 == 1\n",
            ),
            (
                "no-deleted-tests/bad-deleted/base/app_test.py",
                "def test_ok():\n    assert 1 == 1\n",
            ),
            ("no-deleted-tests/bad-deleted/head/app_test.py", ""),
            (
                "no-weakened-tests/good-kept/base/app_test.py",
                "def test_ok():\n    assert 1 == 1\n    assert 2 == 2\n",
            ),
            (
                "no-weakened-tests/good-kept/head/app_test.py",
                "def test_ok():\n    assert 1 == 1\n    assert 2 == 2\n",
            ),
            (
                "no-weakened-tests/bad-skipped/base/app_test.py",
                "def test_ok():\n    assert 1 == 1\n",
            ),
            (
                "no-weakened-tests/bad-skipped/head/app_test.py",
                "import pytest\n@pytest.mark.skip\ndef test_ok():\n    assert 1 == 1\n",
            ),
            (
                "tests-assert/good-asserts/app_test.py",
                "def run():\n    return 1\n\ndef test_ok():\n    assert run() == 1\n",
            ),
            (
                "tests-assert/bad-empty/app_test.py",
                "def test_ok():\n    x = 1 + 1\n",
            ),
        ],
    },
    Pack {
        name: "hygiene",
        summary: "Keep files under 500 lines, functions readable, and prevent duplicate bodies",
        langs: "all",
        rules_file: "hygiene.lp",
        rules: include_str!("../packs/hygiene.lp"),
        fixtures: &[
            ("file-size/good-short/a.py", "x = 1\n"),
            (
                "file-size/bad-long/a.py",
                include_str!("../packs/fixtures/long.py"),
            ),
            ("function-size/good-small/a.py", "def f():\n    return 1\n"),
            (
                "function-size/bad-large/a.py",
                include_str!("../packs/fixtures/big_fn.py"),
            ),
            (
                "no-duplicate-functions/good-unique/a.py",
                "def a(x):\n    y = x + 1\n    z = y + 2\n    w = z + 3\n    u = w + 4\n    v = u + 5\n    t = v + 6\n    return t\n",
            ),
            (
                "no-duplicate-functions/bad-dup/a.py",
                "def a(x):\n    y = x + 1\n    z = y + 2\n    w = z + 3\n    u = w + 4\n    v = u + 5\n    t = v + 6\n    return t\n\ndef b(x):\n    y = x + 1\n    z = y + 2\n    w = z + 3\n    u = w + 4\n    v = u + 5\n    t = v + 6\n    return t\n",
            ),
        ],
    },
    Pack {
        name: "security",
        summary: "Block dynamic eval/Function, weak MD5/SHA1 hashes, and swallowed errors",
        langs: "all",
        rules_file: "security.lp",
        rules: include_str!("../packs/security.lp"),
        fixtures: &[
            ("no-eval/good-safe/a.py", "def f(x):\n    return int(x)\n"),
            ("no-eval/bad-eval/a.py", "def f(x):\n    return eval(x)\n"),
            (
                "no-weak-hash/good-sha256/a.py",
                "import hashlib\ndef h(x):\n    return hashlib.sha256(x)\n",
            ),
            (
                "no-weak-hash/bad-md5/a.py",
                "import hashlib\ndef h(x):\n    return hashlib.md5(x)\n",
            ),
            (
                "no-swallowed-errors/good-raises/a.py",
                "def f():\n    try:\n        work()\n    except ValueError:\n        raise\n",
            ),
            (
                "no-swallowed-errors/bad-pass/a.py",
                "def f():\n    try:\n        work()\n    except ValueError:\n        pass\n",
            ),
        ],
    },
    Pack {
        name: "cve",
        summary: "Flag only vulnerable packages actually imported by code (pairs with `grasp osv`)",
        langs: "all",
        rules_file: "cve.lp",
        rules: include_str!("../packs/cve.lp"),
        fixtures: &[
            ("no-reachable-vuln/good-clean/app.py", "import json\n"),
            (
                "no-reachable-vuln/good-clean/facts.jsonl",
                "{\"fact\": \"vuln\", \"args\": [\"requests\", \"PYSEC-2026-1\", \"high\"]}\n",
            ),
            (
                "no-reachable-vuln/bad-imports-vuln/app.py",
                "import requests\n",
            ),
            (
                "no-reachable-vuln/bad-imports-vuln/facts.jsonl",
                "{\"fact\": \"vuln\", \"args\": [\"requests\", \"PYSEC-2026-1\", \"high\"]}\n",
            ),
        ],
    },
    Pack {
        name: "go-errors",
        summary: "Prevent context fields in structs, swallowed Go errors, and panic in libraries",
        langs: "go",
        rules_file: "go-errors.lp",
        rules: include_str!("../packs/go-errors.lp"),
        fixtures: &[
            (
                "no-context-in-struct/good-param/go.mod",
                "module example.com/p\n",
            ),
            (
                "no-context-in-struct/good-param/p.go",
                "package p\nimport \"context\"\ntype S struct { Name string }\nfunc F(ctx context.Context) {}\n",
            ),
            (
                "no-context-in-struct/bad-field/go.mod",
                "module example.com/p\n",
            ),
            (
                "no-context-in-struct/bad-field/p.go",
                "package p\nimport \"context\"\ntype S struct { ctx context.Context }\n",
            ),
            (
                "no-swallowed-go-error/good-return/go.mod",
                "module example.com/p\n",
            ),
            (
                "no-swallowed-go-error/good-return/p.go",
                "package p\nfunc F() error {\n\terr := work()\n\tif err != nil {\n\t\treturn err\n\t}\n\treturn nil\n}\n",
            ),
            (
                "no-swallowed-go-error/bad-empty/go.mod",
                "module example.com/p\n",
            ),
            (
                "no-swallowed-go-error/bad-empty/p.go",
                "package p\nfunc F() {\n\terr := work()\n\tif err != nil {\n\t}\n}\n",
            ),
        ],
    },
    Pack {
        name: "fastapi",
        summary: "Require auth dependencies on FastAPI routes and keep DB commits out of helpers",
        langs: "python",
        rules_file: "fastapi.lp",
        rules: include_str!("../packs/fastapi.lp"),
        fixtures: &[
            (
                "route-has-auth/good-authed/app.py",
                "from fastapi import Depends\ndef get_user(): ...\n@router.get(\"/me\")\ndef me(user = Depends(get_user)): ...\n",
            ),
            (
                "route-has-auth/bad-open/app.py",
                "@router.get(\"/me\")\ndef me(): ...\n",
            ),
            (
                "no-session-commit/good-flush/app.py",
                "from sqlalchemy.ext.asyncio import AsyncSession\ndef save(session: AsyncSession):\n    session.flush()\n",
            ),
            (
                "no-session-commit/bad-commit/app.py",
                "from sqlalchemy.ext.asyncio import AsyncSession\ndef save(session: AsyncSession):\n    session.commit()\n",
            ),
        ],
    },
];

pub fn find(name: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.name == name)
}

pub fn install(rules_dir: &Path, pack: &Pack) -> Result<(), String> {
    std::fs::create_dir_all(rules_dir).map_err(|e| e.to_string())?;
    let target = rules_dir.join(pack.rules_file);
    if !target.exists() {
        std::fs::write(&target, pack.rules).map_err(|e| e.to_string())?;
    }
    for (rel, body) in pack.fixtures {
        let p = rules_dir.join("fixtures").join(rel);
        if !p.exists() {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&p, body).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn format_list() -> String {
    let mut out = String::new();
    for p in PACKS {
        out.push_str(&format!("  {:<12} {:<7} {}\n", p.name, p.langs, p.summary));
    }
    out
}
