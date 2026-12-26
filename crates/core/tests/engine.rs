//! Rule engine tests: rollback, awkward strings, rejected rules, arithmetic, aggregates, tuples,
//! pools under `not`, negated aggregates, explain, and rule error reporting.

use grasp_core::rules;
use grasp_engine::Engine;
use grasp_engine::store::Term;
use grasp_link::q;

fn eval(text: &str, facts: &[&str]) -> Engine {
    let mut e = Engine::new(text).unwrap_or_else(|err| panic!("failed to compile:\n{text}\n{err}"));
    let mut buf = vec![];
    for f in facts {
        e.stage(f, true, &mut buf).unwrap();
    }
    e.commit().unwrap();
    e
}

fn sorted_model(e: &Engine) -> Vec<String> {
    let mut m = e.model();
    m.sort();
    m
}

#[test]
fn a_bad_update_changes_nothing() {
    let mut e = eval("p(X) :- e(X).", &["e(a)"]);
    let mut buf = vec![];
    let bad = (|| -> Result<(), String> {
        e.stage("e(a)", false, &mut buf)?;
        e.stage("e(b)", true, &mut buf)?;
        e.stage("e(X", true, &mut buf)?;
        Ok(())
    })();
    assert!(bad.is_err());
    e.rollback();
    e.commit().unwrap();
    assert_eq!(e.model(), vec!["p(a)"]);

    e.stage("e(a)", false, &mut buf).unwrap();
    e.stage("e(c)", true, &mut buf).unwrap();
    e.commit().unwrap();
    assert_eq!(e.model(), vec!["p(c)"]);
}

#[test]
fn awkward_strings_survive() {
    let s = "a\"b\\c\nd é 😀 %* not a comment";
    let fact = format!("e({})", q(s));
    let e = eval("p(X) :- e(X).", &[&fact]);
    let rows = e.rows("p", 1);
    assert_eq!(rows.len(), 1);
    assert!(matches!(e.terms.get(rows[0][0]), Term::Str(got) if got == s));
}

#[test]
fn unsupported_rules_are_rejected() {
    let bad = [
        "p(X) :- not e(X).",
        "p(X) :- e(Y).",
        "p(X) :- e(X), X < Y.",
        "p(_) :- e(_).",
        "p(X) :- e(X), not p(X).",
        "p(X) :- e(X), not q(X). q(X) :- p(X).",
        "p(X) :- e(Y), X = Y+Z.",
        "p(X) :- e(X+1).",
        "p(Y) :- e(X), Y = -X.",
        "p(X) :- e(X), X > 3000000000.",
        "p(X) :- e(X), X > 1 & 2.",
        "p(N) :- N = #sum+ { X : e(X) }.",
        "p(N) :- N = #avg { X : e(X) }.",
        "p(X) :- e(X), #count { Y : e(Y) }.",
        "p(N) :- N = #count { X : e(X), #count { Y : e(Y) } > 1 }.",
        "p(N) :- N = #count { X : e((X;a)) }.",
        "p(N) :- N = #sum { : e(X) }.",
        "p(N) :- N = #count { X : p(X) }.",
        "p(X) :- e(X), #count { Y : q(Y) } > 0. q(X) :- p(X).",
        "p(N) :- N = #count { _ : e(X) }.",
        "p(X) :- e(X), { q(X) }.",
        "{ p(X) } :- e(X).",
        ":- e(X).",
        "p(X) ; q(X) :- e(X).",
        "#show p/1.",
        "p(a)",
        "p(\"a).",
    ];
    for text in bad {
        assert!(Engine::new(text).is_err(), "expected error for: {text}");
    }
}

#[test]
fn arithmetic_matches_clingo_semantics() {
    let cases: &[(&str, &[&str])] = &[
        ("q(X) :- X = -7/2.", &["q(-3)"]),
        ("q(X) :- X = 7/-2.", &["q(-3)"]),
        ("q(X) :- X = -7\\2.", &["q(-1)"]),
        ("q(X) :- X = 7\\-2.", &["q(1)"]),
        ("q(X) :- X = 2**3**2.", &["q(512)"]),
        ("q(X) :- X = -2**2.", &["q(4)"]),
        ("q(X) :- X = 1+2*3-4.", &["q(3)"]),
        ("q(X) :- X = (1+2)*3.", &["q(9)"]),
        ("q(X) :- X = 10-3-2.", &["q(5)"]),
        ("q(X) :- X = 7/2*2.", &["q(6)"]),
        ("q(X) :- X = 2**-1.", &["q(0)"]),
        ("q(X) :- X = 0**-1.", &[]),
        ("q(X) :- X = 0**0.", &["q(1)"]),
        ("q(X) :- X = 1/0.", &[]),
        ("q(X) :- X = 1\\0.", &[]),
        ("q(X) :- X = 2**31.", &["q(-2147483648)"]),
        ("q(X) :- X = 2147483647+1.", &["q(-2147483648)"]),
        ("q(X) :- X = 3+f(a).", &[]),
        ("q(f(X+1)) :- X = 1.", &["q(f(2))"]),
        ("p(a). p(1). q(X+1) :- p(X).", &["p(1)", "p(a)", "q(2)"]),
        (
            "p(a). p(1). q(X) :- p(X), X+1 > 1.",
            &["p(1)", "p(a)", "q(1)"],
        ),
        ("p(a). r :- not s(a+1).", &["p(a)"]),
        ("p(1). s(2). r(X) :- p(X), not s(X+1).", &["p(1)", "s(2)"]),
        (
            "p(1). s(3). r(X) :- p(X), not s(X+1).",
            &["p(1)", "r(1)", "s(3)"],
        ),
        ("p(f(2)). q(Y) :- p(X), X = f(Y).", &["p(f(2))", "q(2)"]),
        ("p(f(2)). q(Y) :- p(X), f(Y) = X.", &["p(f(2))", "q(2)"]),
    ];
    for &(prog, want) in cases {
        let got = sorted_model(&eval(prog, &[]));
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        assert_eq!(got, want, "program: {prog}");
    }
}

#[test]
fn aggregates_tuples_pools_and_negation() {
    let cases: &[(&str, &[&str])] = &[
        (
            "p(1). p(2). p(a). q(N) :- N = #count{ X : p(X) }.",
            &["p(1)", "p(2)", "p(a)", "q(3)"],
        ),
        (
            "p(1). p(2). p(a). q(N) :- N = #sum{ X : p(X) }.",
            &["p(1)", "p(2)", "p(a)", "q(3)"],
        ),
        (
            "p(1). p(2). p(a). q(N) :- N = #min{ X : p(X) }.",
            &["p(1)", "p(2)", "p(a)", "q(1)"],
        ),
        (
            "p(1). p(2). p(a). q(N) :- N = #max{ X : p(X) }.",
            &["p(1)", "p(2)", "p(a)", "q(a)"],
        ),
        ("q(N) :- N = #min{ X : p(X) }.", &["q(#sup)"]),
        ("q(N) :- N = #max{ X : p(X) }.", &["q(#inf)"]),
        ("q(N) :- N = #count{ X : p(X) }.", &["q(0)"]),
        ("q(N) :- N = #sum{ X : p(X) }.", &["q(0)"]),
        (
            "p(1,a). p(1,b). q(N) :- N = #sum{ X : p(X,Y) }.",
            &["p(1,a)", "p(1,b)", "q(1)"],
        ),
        (
            "p(1,a). p(1,b). q(N) :- N = #sum{ X,Y : p(X,Y) }.",
            &["p(1,a)", "p(1,b)", "q(2)"],
        ),
        (
            "p(1). p(2). q(F) :- p(F), #count{ G : p(G), G < F } = 1.",
            &["p(1)", "p(2)", "q(2)"],
        ),
        (
            "p(2147483647). p(1). q(N) :- N = #sum{ X : p(X) }.",
            &["p(1)", "p(2147483647)", "q(-2147483648)"],
        ),
        // Tuples and clingo ordering
        (
            "p((1,2)). p((3,4)). q(X,Y) :- p((X,Y)).",
            &["p((1,2))", "p((3,4))", "q(1,2)", "q(3,4)"],
        ),
        (
            "p((a,b)). p(f(a,b)). q(X) :- p(X), X < f(a,b).",
            &["p((a,b))", "p(f(a,b))", "q((a,b))"],
        ),
        (
            "p((1,)). p(f(1)). q(X) :- p(X), X < f(1).",
            &["p((1,))", "p(f(1))", "q((1,))"],
        ),
        ("p(a). p(()). q(X) :- p(X), X > a.", &["p(())", "p(a)"]),
        // Pools under `not` expand at rule level
        (
            "e(1). e(2). q(1,a). p(X) :- e(X), not q(X,(a;b)).",
            &["e(1)", "e(2)", "p(1)", "p(2)", "q(1,a)"],
        ),
        (
            "e(1). q(1,a). q(1,b). p(X) :- e(X), not q(X,(a;b)).",
            &["e(1)", "q(1,a)", "q(1,b)"],
        ),
        // Stratified negated aggregates
        (
            "e(1). e(2). p(X) :- e(X), not #count { Y : e(Y) } > 1.",
            &["e(1)", "e(2)"],
        ),
        (
            "e(1). p(X) :- e(X), not #count { Y : e(Y) } > 1.",
            &["e(1)", "p(1)"],
        ),
        (
            "e(1). p(X) :- e(X), not #min { Y : r(Y) } < 5.",
            &["e(1)", "p(1)"],
        ),
        (
            "e(1). e(2). p(X) :- e(X), not #sum { Y : e(Y) } = 3.",
            &["e(1)", "e(2)"],
        ),
        (
            "e(1). e(2). p(X) :- e(X), not #sum { Y : e(Y) } = 4.",
            &["e(1)", "e(2)", "p(1)", "p(2)"],
        ),
    ];
    for &(prog, want) in cases {
        let got = sorted_model(&eval(prog, &[]));
        let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        assert_eq!(got, want, "program: {prog}");
    }
}

#[test]
fn zero_arity_relation_updates_do_not_panic() {
    let mut e = eval("r :- e(1). p(X) :- e(X), r.", &["e(1)"]);
    assert_eq!(sorted_model(&e), vec!["p(1)", "r"]);
    let mut buf = vec![];
    e.stage("e(1)", false, &mut buf).unwrap();
    e.stage("e(2)", true, &mut buf).unwrap();
    e.commit().unwrap();
    assert_eq!(sorted_model(&e), Vec::<String>::new());
}

#[test]
fn explain_shows_each_rule_as_operators() {
    let mut e = eval(
        "p(X,N) :- e(X,_), N = #count{ Y : g(X,Y) }, N > 1. q(X) :- e(X,Y), not g(Y,X), Z = Y+1, e(Z,_).",
        &["e(1,2)", "g(1,3)", "g(1,4)"],
    );
    let text = e.explain();
    assert!(text.contains("= #Count of `agg 0 elem`"), "{text}");
    assert!(text.contains("agg    #0 = agg 0(X)"), "{text}");
    assert!(text.contains("let    N = #0"), "{text}");
    assert!(text.contains("filter N > 1"), "{text}");
    assert!(text.contains("let    Z = (Y+1)"), "{text}");
    assert!(text.contains("absent g(Y, X)"), "{text}");
}

#[test]
fn rule_errors_name_the_file_and_line() {
    let files = vec![
        ("a.lp".to_string(), "a(X) :- module(X,_,_).\n".to_string()),
        ("b.lp".to_string(), "\nb(X) :- a(Y), X != Y.\n".to_string()),
    ];
    let err = match rules::validate(files) {
        Err(e) => e,
        Ok(_) => panic!("expected validation error"),
    };
    assert!(err.contains("b.lp:2:") && err.contains("bound"), "{err}");
}

#[test]
fn rules_that_never_end_are_an_error() {
    for text in [
        "n(1). n(X+1) :- n(X).",
        "n(X) :- e(X). n(f(X)) :- n(X).",
        "n(X,0) :- e(X). n(X,N+1) :- m(X,N). m(X,N) :- n(X,N).",
    ] {
        let mut e = Engine::new(text).unwrap();
        e.stage("e(a)", true, &mut vec![]).unwrap();
        let said = e.commit().unwrap_err();
        assert!(said.contains("never ends"), "{text}: {said}");
    }
    let e = eval("n(1). n(X+1) :- n(X), X < 500.", &[]);
    assert_eq!(e.model().len(), 500);
}

#[test]
fn a_statement_stands_for_a_limited_number_of_rules() {
    assert!(Engine::new("p(1..1000).").is_ok());
    for text in ["p(1..1001).", "p((1..1000),(1..1000),(1..1000))."] {
        assert!(Engine::new(text).is_err(), "{text}");
    }
}
