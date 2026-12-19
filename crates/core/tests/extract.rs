//! The Python extractor: accepted constructs, rejected invalid Python, nesting bounds,
//! string-annotation call sites, surrogates, encodings, and incremental Program caching.

mod common;

use common::link_all;
use grasp_core::program::Program;
use grasp_ir::Expr;
use grasp_python::parse;

const SAME: &[(&str, &str)] = &[
    ("lambda", "f = lambda x=1, *a, y, **k: x\n"),
    (
        "except-star",
        "try:\n    pass\nexcept* ValueError as e:\n    raise\n",
    ),
    ("except-tuple", "try:\n    pass\nexcept A, B:\n    pass\n"),
    (
        "match",
        "match p:\n    case [1, *r] if r: pass\n    case {'k': v, **kw}: pass\n    case P(x=0) | Q(z) as w: pass\n",
    ),
    (
        "fstrings",
        "x = f'{a!r:>{w}} {b=} {c=!s:10} {{d}} {f\"{e}\"} {g:{h:{i}}}'\n",
    ),
    ("tstring", "x = t'a{b!r:>3}c'\n"),
    (
        "crlf",
        "import os\r\ndef f():\r\n    # c\r\n    return os.x(1)\r\n",
    ),
    ("lone-cr", "import os\rdef f():\r    return 1\r"),
    ("decorated", "@d  # c\n# more\n@e\ndef f():\n    pass\n"),
    (
        "continuations",
        "x = 1 + \\\n    2\nif a < b \\\n    <= c:\n    pass\n",
    ),
    (
        "with",
        "with (open(a) as f, open(b) as g):\n    pass\nasync def h():\n    async with a as b, c:\n        pass\n",
    ),
    (
        "imports",
        "try:\n    import a.b.c as d\nexcept ImportError:\n    from . import e\nfrom ...g.h import i as j, k\n",
    ),
    (
        "string-annotations",
        "def f(x: 'int', y: 'List[\"A\"]' = 'q') -> 'B': pass\nz: ' C' = 1\nw: 'D(1)' = 2\n",
    ),
    (
        "class",
        "class A(B, metaclass=M):\n    x: int = 1\n    def __init__(self):\n        self.y: int = 2\n",
    ),
    (
        "newtype",
        "from typing import NewType\nUID = NewType('UID', int)\n",
    ),
    ("unions", "type X = A[B] | C | D\nv: A | B | C\n"),
    (
        "starred",
        "def f(s: S[*tuple[A, ...]]): pass\nids: list[T] = [*d.entries, *g(1), *h[0]]\n",
    ),
    ("type-call", "type(x).y = 1\ntype(x, y).z = 2\n"),
    ("print-chevron", "print >>sys.stderr, 'x'\n"),
    (
        "strings",
        "x = r'\\\\' + r'a\\'' + '\\N{BULLET}' + '\\N{BYTE ORDER MARK}' + '\\x41'\ny = b'a' b'b'\n",
    ),
    (
        "big-int",
        "x = 123456789012345678901234567890123456789012 + 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF\n",
    ),
    (
        "keyword-names",
        "match = 1\ncase = 2\ntype = 3\nprint(match, case, type)\n",
    ),
    (
        "walrus",
        "[y := f(x) for x in z]\nif (n := len(a)) > 10: pass\n",
    ),
    (
        "tests",
        "def test_x():\n    assert a == b\n    assert x is not None\n    with pytest.raises(E): f()\n    return\n    assert 1\n",
    ),
    ("unicode", "café = 1\nπ = café\n"),
    ("empty", ""),
    ("no-newline", "x = 1"),
    (
        "type-defaults",
        "class A[T = int, *Ts = *tuple[int], **P = [int]]:\n    pass\n\
         def f[T: str = 'g(1)', U = h(2)]() -> T: pass\ntype X[T = int,] = list[T]\n",
    ),
    (
        "surrogates",
        "x = '\\ud800'\ny = {'\\udc80': '\\ud83d\\ude00'}\ndef f(a: '\\ud800'): pass\n",
    ),
    ("utf-8-cookie", "# coding: UTF_8\nx = '\u{e9}'\n"),
    ("bom-cookie", "\u{feff}# coding: utf-8\nx = '\u{e9}'\n"),
];

const SAME_BYTES: &[(&str, &[u8])] = &[
    (
        "latin-1",
        b"# -*- coding: latin-1 -*-\nx = 'caf\xe9'  # caf\xe9\ndef f():\n    return 'caf\xe9'\n",
    ),
    ("cp1252", b"# coding: cp1252\nx = '\x80'\n"),
    (
        "cookie-second-line",
        b"#!/usr/bin/env python\n# vim: set fileencoding=iso-8859-15 :\nx = '\xa4'\n",
    ),
    (
        "cookie-decodes-first-line",
        b"# \xff\n# coding: latin-1\nx = 1\n",
    ),
];

const REJECTED: &[(&str, &[u8])] = &[
    ("py2-print", b"print 'x'\n"),
    ("no-indent", b"if x:\npass\n"),
    ("tab-error", b"if x:\n\tpass\n        pass\n"),
    ("unexpected-indent", b" x = 1\n"),
    ("walrus-statement", b"x := 1\n"),
    ("default-order", b"def f(a=1, b): pass\n"),
    ("bare-star", b"def f(*): pass\n"),
    ("positional-after-keyword", b"f(a=1, b)\n"),
    ("star-after-double-star", b"f(**k, *a)\n"),
    ("delete-call", b"del f()\n"),
    ("augment-tuple", b"a, b += 1\n"),
    ("with-call", b"with a as f(): pass\n"),
    ("generator-argument", b"f(x for x in y, 1)\n"),
    ("comprehension-tuple", b"[i for i in 1, 2]\n"),
    ("lone-star", b"a = (*b)\n"),
    ("annotated-list", b"[x]: int\n"),
    ("conversion", b"f'{a!x}'\n"),
    ("lambda-interpolated", b"f'{lambda: 1}'\n"),
    ("numbers", b"x = 0777 + 1_\n"),
    ("prefix", b"x = ur'a'\n"),
    ("bytes", "x = b'é'\n".as_bytes()),
    ("char-name", b"x = '\\N{LATIN SMALL LETTER_A}'\n"),
    ("not-equal", b"1 <> 2\n"),
    ("mapping-rest", b"match x:\n    case {**a, **b}: pass\n"),
    ("nul", b"x = 1\0\n"),
    ("default-in-subscript", b"x: list[T=int]\n"),
    ("starred-default", b"class A[T=*x]: pass\n"),
    ("double-starred-default", b"class A[**P=*x]: pass\n"),
    ("walrus-default", b"class A[T=x:=1]: pass\n"),
    ("loose-starred-default", b"class A[*Ts=*a or b]: pass\n"),
    ("not-utf-8", b"x = '\xff'\n"),
    (
        "cookie-after-code",
        b"x = 1\n# coding: latin-1\ny = '\xe9'\n",
    ),
    (
        "cookie-on-third-line",
        b"#\n#\n# coding: latin-1\ny = '\xe9'\n",
    ),
    ("bom-and-cookie", b"\xef\xbb\xbf# coding: latin-1\nx = 1\n"),
    ("unknown-encoding", b"# coding: nope\nx = 1\n"),
    ("undefined-byte", b"# coding: cp1252\nx = '\x81'\n"),
];

#[test]
fn valid_constructs_parse_deterministically() {
    for path in ["pkg/mod.py", "pkg/__init__.py", "tests/test_mod.py"] {
        for &(name, src) in SAME {
            let a = parse(path, src.as_bytes());
            let b = parse(path, src.as_bytes());
            assert!(a.error.is_none(), "{name} ({path}): {:?}", a.error);
            assert_eq!(a, b, "{name} ({path})");
        }
        for &(name, src) in SAME_BYTES {
            let ir = parse(path, src);
            assert!(ir.error.is_none(), "{name} ({path}): {:?}", ir.error);
        }
    }
}

#[test]
fn invalid_python_is_rejected() {
    for &(name, src) in REJECTED {
        let ir = parse("pkg/mod.py", src);
        assert!(ir.error.is_some(), "expected rejection for {name}");
    }
    let deep_brackets = format!("x = {}1{}\n", "(".repeat(201), ")".repeat(201));
    assert!(
        parse("pkg/mod.py", deep_brackets.as_bytes())
            .error
            .is_some()
    );
}

#[test]
fn nesting_past_the_bound_fails() {
    let ok = format!("x = {}\n", vec!["a"; 190].join(" | "));
    let bad = format!("x = {}\n", vec!["a"; 210].join(" | "));
    assert!(parse("pkg/mod.py", ok.as_bytes()).error.is_none());
    let err = parse("pkg/mod.py", bad.as_bytes())
        .error
        .unwrap_or_default();
    assert!(err.contains("RecursionError"), "{err}");
}

#[test]
fn calls_in_string_annotations_are_site_zero() {
    let ir = parse("pkg/mod.py", b"def f(x: 'g(1)', y=h(2)): pass\n");
    let mut got: Vec<(u32, &str)> = ir.calls.iter().map(|c| (c.site, c.name.as_str())).collect();
    got.sort();
    assert_eq!(got, vec![(0, "g"), (1, "h")]);
}

#[test]
fn program_reuses_unchanged_irs() {
    let mut prog = Program::default();
    let files1 = vec![
        ("b.py".to_string(), b"import a\n".to_vec()),
        ("a.py".to_string(), b"x = 1\n".to_vec()),
    ];
    let first = prog.irs(files1);
    let files2 = vec![
        ("b.py".to_string(), b"import a\n".to_vec()),
        ("a.py".to_string(), b"x = 2\n".to_vec()),
    ];
    let second = prog.irs(files2);
    assert!(std::rc::Rc::ptr_eq(&first[0], &second[0]));
    assert!(!std::rc::Rc::ptr_eq(&first[1], &second[1]));
}

#[test]
fn a_surrogate_survives_into_the_ir_and_the_facts() {
    let ir = parse("pkg/mod.py", b"x = '\\ud800'\n");
    let bs = &ir.scopes["pkg.mod"].names["x"];
    match &bs[0] {
        grasp_ir::Binding::Var {
            value: Expr::Str(s),
            ..
        } => assert_eq!(s.codes().collect::<Vec<_>>(), vec![0xD800]),
        other => panic!("unexpected binding: {other:?}"),
    }
    let facts = link_all(&[("pkg/mod.py", "x = '\\ud800'\n")]);
    assert!(facts.contains(r#"value("pkg.mod.x",str("<U+D800>"))"#));
}

#[test]
fn multi_byte_encodings_are_not_supported() {
    let ir = parse("pkg/mod.py", b"# coding: shift_jis\nx = '\x93\xfa'\n");
    let err = ir.error.unwrap_or_default();
    assert!(err.contains("not supported"), "{err}");
}
