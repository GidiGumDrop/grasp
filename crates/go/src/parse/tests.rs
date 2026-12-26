//! What the parser makes of Go, shown as `Kind(child ..)` with each leaf's text.

use super::{Kind, Node, parse};

fn show(n: Node<'_>) -> String {
    let kids: Vec<String> = n.children().map(show).collect();
    match (kids.is_empty(), n.kind()) {
        (true, Kind::Block | Kind::Arguments | Kind::Struct | Kind::Interface) => {
            format!("{:?}", n.kind())
        }
        (true, _) => n.text().to_string(),
        (false, Kind::Other) => format!("({})", kids.join(" ")),
        (false, k) => format!("{k:?}({})", kids.join(" ")),
    }
}

/// The declarations of a file.
fn items(src: &str) -> String {
    match parse(&format!("package p\n{src}")) {
        Ok(t) => t.root().children().map(show).collect::<Vec<_>>().join(" "),
        Err(line) => format!("error on line {line}"),
    }
}

/// The statements of a function's body.
fn body(src: &str) -> String {
    let all = items(&format!("func f() {{ {src} }}"));
    match all
        .strip_prefix("Function(f () Block(")
        .and_then(|rest| rest.strip_suffix("))"))
    {
        Some(rest) => rest.to_string(),
        None => all,
    }
}

#[test]
fn operators_hold_by_precedence() {
    assert_eq!(
        body("a + b * c == d && !e"),
        "ExpressionStatement(Binary(Compare(Binary(a Binary(b c)) d) (e)))"
    );
    assert_eq!(
        body("-a.b() != nil"),
        "ExpressionStatement(NotEqual((Call(Selector(a b) Arguments)) nil))"
    );
    assert_eq!(
        body("x.(T).a"),
        "ExpressionStatement(Selector(TypeAssertion(x T) a))"
    );
}

#[test]
fn a_generic_call_calls_the_function() {
    assert_eq!(
        body("f[T](x)"),
        "ExpressionStatement(Call(f (T) Arguments(x)))"
    );
    assert_eq!(
        body("p.F[int, []string]()"),
        "ExpressionStatement(Call(Selector(p F) (int (string)) Arguments))"
    );
    assert_eq!(
        body("a[0](x)"),
        "ExpressionStatement(Call(Index(a 0) Arguments(x)))"
    );
    assert_eq!(body("a[1:]"), "ExpressionStatement((a 1))");
}

#[test]
fn comments_are_not_arguments() {
    assert_eq!(
        body("a /* b */ (c, /* d */ e)"),
        "ExpressionStatement(Call(a Arguments(c e)))"
    );
}

#[test]
fn a_type_reads_as_one_where_a_value_could_stand() {
    assert_eq!(
        body("make([]T, n); make(x)"),
        "ExpressionStatement(Call(make Arguments((T) n))) ExpressionStatement(Call(make Arguments(x)))"
    );
    assert_eq!(
        body("[]byte(s); (*T)(p)"),
        "ExpressionStatement(((byte) Arguments(s))) ExpressionStatement(Call(Parenthesized((T)) Arguments(p)))"
    );
    assert_eq!(
        body("x := T{a: 1, b: {2}}"),
        "Assign(ExpressionList(x) ExpressionList(Composite(T (KeyValue(a 1) KeyValue(b (2))))))"
    );
}

#[test]
fn a_brace_after_a_condition_opens_the_block() {
    assert_eq!(
        body("if x == (T{}) { a() }"),
        "If(Compare(x Parenthesized(Composite(T {}))) Block(ExpressionStatement(Call(a Arguments))))"
    );
    assert_eq!(
        body("switch f(T{}) { }"),
        "(Call(f Arguments(Composite(T {}))))"
    );
    assert_eq!(
        body("if x := f(); x { } else if b { } else { return a, nil }"),
        "If(Assign(ExpressionList(x) ExpressionList(Call(f Arguments))) x Block If(b Block Block(Return(a nil))))"
    );
    assert_eq!(
        body("if err != nil { continue }"),
        "If(NotEqual(err nil) Block(continue))"
    );
}

#[test]
fn loops_and_cases() {
    assert_eq!(
        body(
            "for i := range n { }; for range 3 { }; for ; ; { }; for i := 0; i < n; i++ { }; for { }"
        ),
        "(Range(ExpressionList(i) n) Block) (3 Block) (Block) (Assign(ExpressionList(i) ExpressionList(0)) Compare(i n) (i) Block) (Block)"
    );
    assert_eq!(
        body("switch x := y.(type) { case A, *B: a(); default: }"),
        "((ExpressionList(x) ExpressionList(TypeSwitch(y))) (A (B) ExpressionStatement(Call(a Arguments))) default:)"
    );
    assert_eq!(
        body("select { case v, ok := <-c: a(); case c <- 1: }"),
        "(((v ok (c)) ExpressionStatement(Call(a Arguments))) ((c 1)))"
    );
    assert_eq!(
        body("outer: for { break outer }; end: "),
        "(Block(break outer))"
    );
}

#[test]
fn declarations() {
    assert_eq!(
        items("import \"a/b\"\nimport ( x \"c\"\n _ \"d\"\n)"),
        "Import(\"a/b\") Import(x \"c\") Import(_ \"d\")"
    );
    assert_eq!(
        items("const a, b = 1, 2\nconst ( c T = iota\n d )"),
        "ConstSpec(a b ExpressionList(1 2)) ConstSpec(c T ExpressionList(iota)) ConstSpec(d)"
    );
    assert_eq!(
        items("type A struct { b, c int `t`\n *p.E\n F[int]\n}"),
        "TypeSpec(A Struct(FieldDeclaration(b c int) FieldDeclaration(p.E) FieldDeclaration(GenericType(F int))))"
    );
    assert_eq!(
        items(
            "type C[T any, U ~int | string] []T\ntype D [n]int\ntype E interface { f(int) string; ~int | p.Q }"
        ),
        "TypeSpec(C (T)) TypeSpec(D (n int)) TypeSpec(E Interface(Signature(f (Parameter(int)) string) (int p.Q)))"
    );
}

#[test]
fn functions() {
    assert_eq!(
        items("func (r *T[K]) m(a, b int, c ...string) (x int, err error) { }"),
        "Method((Parameter(r Pointer(GenericType(T K)))) m (Parameter(a b int) Parameter(c string)) (Parameter(x int) Parameter(err error)) Block)"
    );
    assert_eq!(
        items("func f[T any](T, *p.U) p.V[T]"),
        "Function(f (Parameter(T) Parameter(Pointer(p.U))) GenericType(p.V T))"
    );
    assert_eq!(
        items("func f(func(int) string, chan<- int) <-chan int"),
        "Function(f (Parameter(((Parameter(int)) string)) Parameter((int))) (int))"
    );
}

#[test]
fn what_is_not_go_is_an_error() {
    assert_eq!(items("func f( {}"), "error on line 2");
    assert_eq!(body("a b"), "error on line 2");
    assert_eq!(body("if x = T{}; x { }"), "error on line 2");
    assert_eq!(items("func f() {\n"), "error on line 3");
}
