//! What the parser makes of Rust, shown as `Kind(child, ..)` with each leaf's text.

use super::{Kind, Node, macro_names, parse};

fn show(n: Node<'_>) -> String {
    let kids: Vec<String> = n.children().map(show).collect();
    match (kids.is_empty(), n.kind()) {
        (
            true,
            Kind::Other | Kind::Block | Kind::DeclarationList | Kind::Array | Kind::Arguments,
        ) => {
            format!("{:?}", n.kind())
        }
        (true, _) => n.text().to_string(),
        (false, Kind::Other) => format!("({})", kids.join(" ")),
        (false, k) => format!("{k:?}({})", kids.join(" ")),
    }
}

/// The items of a file.
fn items(src: &str) -> String {
    match parse(src) {
        Ok(t) => t.root().children().map(show).collect::<Vec<_>>().join(" "),
        Err(line) => format!("error on line {line}"),
    }
}

/// The statements of a function's body.
fn body(src: &str) -> String {
    let all = items(&format!("fn f() {{ {src} }}"));
    match all
        .strip_prefix("Function(f Other Block(")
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
        "Binary(Equality(Binary(a Binary(b c)) d) (e))"
    );
    assert_eq!(
        body("a = b = c; 1"),
        "ExpressionStatement(Assign(a Assign(b c))) 1"
    );
    assert_eq!(body("-a.b() as T < c"), "error on line 1");
    assert_eq!(
        body("(-a.b() as T) < c; 1"),
        "ExpressionStatement(Comparison(Parenthesized(Cast((Call(FieldExpression(a b) Arguments)) T)) c)) 1"
    );
    assert_eq!(
        body("a as u8 <= b; 1"),
        "ExpressionStatement(Comparison(Cast(a u8) b)) 1"
    );
    assert_eq!(
        body("a..b + 1; ..; 1"),
        "ExpressionStatement((a Binary(b 1))) ExpressionStatement(Other) 1"
    );
    assert_eq!(
        body("a >> b >= c; a >>= b; 1"),
        "ExpressionStatement(Comparison(Binary(a b) c)) ExpressionStatement(Update(a b)) 1"
    );
}

#[test]
fn a_block_ends_its_statement() {
    assert_eq!(
        body("if a {} *b = 1; 1"),
        "ExpressionStatement(If(a Block)) ExpressionStatement(Assign((b) 1)) 1"
    );
    assert_eq!(
        body("match a {}.b()"),
        "Call(FieldExpression(Match(a) b) Arguments)"
    );
    assert_eq!(
        body("m! {} m!(a); m![b]"),
        "MacroCall(m) ExpressionStatement(MacroCall(m Arguments(a))) MacroCall(m Arguments(b))"
    );
    assert_eq!(
        body("if a == b { c } else if let D(e) = f { g } 1"),
        "ExpressionStatement(If(Equality(a b) Block(c) If(LetCondition(TupleStructPattern(D e) f) Block(g)))) 1"
    );
}

#[test]
fn braces_after_a_name() {
    assert_eq!(
        body("S { a, b: 1, ..c }"),
        "StructExpression(S (ShorthandInitializer(a) FieldInitializer(b 1) BaseInitializer(c)))"
    );
    assert_eq!(
        body("for a in b {} while c {} 1"),
        "ExpressionStatement(For(a b Block)) ExpressionStatement(Loop(c Block)) 1"
    );
    assert_eq!(
        body("if a(S {}) {} 1"),
        "ExpressionStatement(If(Call(a Arguments(StructExpression(S Other))) Block)) 1"
    );
}

#[test]
fn paths_and_type_arguments() {
    assert_eq!(
        body("a::<T>::b; c.d::<Vec<Vec<e>>>(); 1"),
        "ExpressionStatement(ScopedIdentifier(GenericType(a (T)) b)) ExpressionStatement(Call(GenericFunction(FieldExpression(c d) (GenericType(Vec (GenericType(Vec (e)))))) Arguments)) 1"
    );
    assert_eq!(
        body("let a: <T as U>::V = b.0.1; 1"),
        "Let(a ScopedTypeIdentifier((T U) V) FieldExpression(FieldExpression(b 0) 1)) 1"
    );
    assert_eq!(
        items("type A = Box<dyn for<'a> Fn(&'a B) -> C + 'static>;"),
        "TypeAlias(A GenericType(Box (TraitObject(Bounded((Fn Reference('a B) C) 'static)))))"
    );
}

#[test]
fn what_a_macro_is_given() {
    assert_eq!(
        body("m!(\"{}\", a.b(), c = 1,)"),
        "MacroCall(m Arguments(\"{}\" Call(FieldExpression(a b) Arguments) Assign(c 1)))"
    );
    assert_eq!(body("vec![a; 3]"), "MacroCall(vec Arguments(a 3))");
    // Not a list of expressions: nothing is claimed of it.
    assert_eq!(body("m!(a => b)"), "MacroCall(m)");
    assert_eq!(
        body("m!(n!(a => b), c)"),
        "MacroCall(m Arguments(MacroCall(n) c))"
    );
    let t = parse("fn f() { m!(a, b.c, d(e), \"g\") }");
    let names = t.ok().and_then(|t| {
        let call = t.root().first()?.last()?.first()?;
        Some(macro_names(call).join(" "))
    });
    assert_eq!(names.as_deref(), Some("a b c d"));
}

#[test]
fn items_and_their_parts() {
    assert_eq!(
        items("use a::{b, c as d, e::*, self}; pub(crate) mod m;"),
        "Use(ScopedUseList(a UseList(b UseAs(c d) UseWildcard(e) self))) Module(pub(crate) m)"
    );
    assert_eq!(
        items("impl<T: A> B<T> for C where T: D { const E: u8 = 1; fn g(&mut self, x: &T); }"),
        "Impl(((T (A))) GenericType(B (T)) C DeclarationList(Const(E u8 1) FunctionSignature(g (&mut self Parameter(x Reference(T))))))"
    );
    assert_eq!(
        items("#[unsafe(no_mangle)] pub const unsafe extern \"C\" fn a() {} m!(b);"),
        "AttributeItem(Attribute(no_mangle)) Function(pub const unsafe extern \"C\" a Other Block) MacroCall(m Arguments(b))"
    );
    assert_eq!(
        items("enum E { A(u8), B { c: D }, F = 1 } macro_rules! m { ($a:tt) => {} }"),
        "Enum(E (EnumVariant(A (u8)) EnumVariant(B FieldList(FieldDeclaration(c D))) EnumVariant(F 1))) MacroDefinition(m)"
    );
    // On nightly, and in the standard library.
    assert_eq!(
        items("const impl A for B {} pub impl(crate) unsafe trait T {}"),
        "Impl(A B DeclarationList) Trait(pub T DeclarationList)"
    );
}

#[test]
fn patterns() {
    assert_eq!(
        body(
            "match a { B(x) | C { y, ref z, .. } if d => {} 1..=2 | 3.. => e, f @ &(g, _) => {} }"
        ),
        "Match(a MatchArm(MatchPattern(OrPattern(TupleStructPattern(B x) StructPattern(C FieldPattern(y) FieldPattern(z) Other)) d) Block) MatchArm(MatchPattern(OrPattern((1 2) (3))) e) MatchArm(MatchPattern(CapturedPattern(f ((g Other)))) Block))"
    );
    assert_eq!(
        body("|a, mut b: B, _| a"),
        "Closure((a Parameter(b B) Other) a)"
    );
}

#[test]
fn an_error_names_its_line() {
    assert_eq!(items("fn a() {}\nfn b( {\n}\n"), "error on line 2");
    assert_eq!(items("fn a() {\n  let = 1;\n}"), "error on line 2");
    assert_eq!(items("fn a() {}\n\n\"open"), "error on line 3");
}

#[test]
fn deep_nesting_is_read() {
    let deep =
        |open: &str, close: &str| format!("{}1{}", open.repeat(20_000), close.repeat(20_000));
    assert!(parse(&format!("fn f() {{ {} }}", deep("(", ")"))).is_ok());
    assert!(parse(&format!("fn f() {{ {} }}", deep("-", ""))).is_ok());
    assert!(parse(&format!("fn f() {{ {} }}", deep("m!(", ")"))).is_ok());
    assert!(parse(&format!("fn f() {{ {} }}", deep("{", "}"))).is_ok());
}
