//! What the parser makes of TypeScript, shown as `Kind(child ..)` with each leaf's text.

use super::{Kind, Node, parse};

fn show(n: Node<'_>) -> String {
    let kids: Vec<String> = n.children().map(show).collect();
    match (kids.is_empty(), n.kind()) {
        (true, Kind::Block | Kind::Arguments | Kind::Parameters | Kind::Type | Kind::Template) => {
            format!("{:?}", n.kind())
        }
        (true, _) => n.text().to_string(),
        (false, Kind::Other) => format!("({})", kids.join(" ")),
        (false, k) => format!("{k:?}({})", kids.join(" ")),
    }
}

fn read(src: &str, jsx: bool) -> String {
    match parse(src, jsx) {
        Ok(t) => t.root().children().map(show).collect::<Vec<_>>().join(" "),
        Err(line) => format!("error on line {line}"),
    }
}

/// What `.ts` holds.
fn ts(src: &str) -> String {
    read(src, false).replace("ExpressionStatement", "Do")
}

/// What `.tsx` and `.js` hold.
fn tsx(src: &str) -> String {
    read(src, true).replace("ExpressionStatement", "Do")
}

#[test]
fn operators_hold_by_precedence() {
    assert_eq!(
        ts("a + b * c === d && !e"),
        "Do(Binary(Compare(Binary(a Binary(b c)) d) (e)))"
    );
    assert_eq!(ts("a ** b ** c"), "Do(Binary(a Binary(b c)))");
    assert_eq!(
        ts("a?.b?.[c]?.(d)"),
        "Do(Call(Subscript(Access(a b) c) Arguments(d)))"
    );
    assert_eq!(ts("a!.b != c"), "Do(Compare(Access((a) b) c))");
    assert_eq!(
        ts("x = y = z; x += 1; x++"),
        "Do(Assign(x Assign(y z))) Do(Update(x 1)) Do((x))"
    );
    assert_eq!(
        ts("1 << 2; a >> b >= c; a >>>= b; a<b>>c"),
        "Do(Binary(1 2)) Do(Compare(Binary(a b) c)) Do(Update(a b)) Do(Compare(a Binary(b c)))"
    );
    assert_eq!(
        ts("typeof a.b; void 0; delete a[b]"),
        "Do((Access(a b))) Do((0)) Do((Subscript(a b)))"
    );
    assert_eq!(ts("#a in b"), "Do(Binary(#a b))");
}

#[test]
fn a_choice_is_not_an_arrow_function() {
    assert_eq!(
        ts("a ? (b) : c => d"),
        "Do(Choice(a Parenthesized(b) Arrow(c d)))"
    );
    assert_eq!(
        ts("a ? (b): c => d : e"),
        "Do(Choice(a Arrow(Parameters(Parameter(b)) Type d) e))"
    );
    assert_eq!(ts("a ? b : c ? d : e"), "Do(Choice(a b Choice(c d e)))");
}

#[test]
fn the_end_of_a_line_can_end_a_statement() {
    assert_eq!(ts("a\nb\n++c"), "Do(a) Do(b) Do((c))");
    assert_eq!(ts("a\n(b)"), "Do(Call(a Arguments(b)))");
    assert_eq!(ts("let a\n!b"), "Variable(a) Do((b))");
    assert_eq!(ts("return\na"), "return Do(a)");
    assert_eq!(ts("return a"), "Return(a)");
    assert_eq!(
        ts("yield; yield* a; await a.b"),
        "Do(yield) Do((a)) Do(Await(Access(a b)))"
    );
}

#[test]
fn arrow_functions_and_brackets() {
    assert_eq!(
        ts(
            "x => x; (a, b = 1, ...c) => {}; async (a: any): Promise<void> => a; <T,>(a: T) => a; async x => x; (a)"
        ),
        "Do(Arrow(x x)) Do(Arrow(Parameters(Parameter(a) Parameter(b 1) Parameter((c))) Block)) Do(Arrow(Parameters(Parameter(a Type(any))) Type a)) Do(Arrow(<T,> Parameters(Parameter(a Type)) a)) Do(Arrow(x x)) Do(Parenthesized(a))"
    );
    assert_eq!(
        ts("(a, b); async(a)"),
        "Do(Parenthesized((a b))) Do(Call(async Arguments(a)))"
    );
}

#[test]
fn type_arguments_are_told_from_comparisons() {
    assert_eq!(
        ts(
            "f<A>(x); f<A, B<C>>(x); a < b; a < b > c; f<A>; new A<B>(c); new A; new a.b(c).d; new (f())"
        ),
        "Do(Call(f Arguments(x))) Do(Call(f Arguments(x))) Do(Compare(a b)) Do(Compare(Compare(a b) c)) Do((f)) Do(New(A Arguments(c))) Do(New(A)) Do(Access(New(Access(a b) Arguments(c)) d)) Do(New(Parenthesized(Call(f Arguments))))"
    );
    assert_eq!(ts("<const>a"), "Do((a))");
    assert_eq!(ts("<T>a; <any>b"), "Do((Type a)) Do((Type(any) b))");
}

#[test]
fn a_slash_divides_or_begins_a_regex() {
    assert_eq!(
        ts("a / b / c; /a[/]b/g.test(c); x = /=/; (a) / b"),
        "Do(Binary(Binary(a b) c)) Do(Call(Access(/a[/]b/g test) Arguments(c))) Do(Assign(x /=/)) Do(Binary(Parenthesized(a) b))"
    );
}

#[test]
fn templates_hold_their_expressions() {
    assert_eq!(
        ts("`a`; `a${b}c${`d${e}`}f`; g`x${y}`"),
        "Do(Template) Do(Template(b Template(e))) Do(Call(g Template(y)))"
    );
}

#[test]
fn literals_and_words() {
    assert_eq!(
        ts(
            "[a, , ...b]; ({a, b: c, [d]: e, f() {}, get g() { return 1 }, async *h() {}, get: 1, ...i})"
        ),
        "Do(Array(a (b))) Do(Parenthesized(Object(a Pair(b c) Pair(Property(d) e) Method(f Parameters Block) Method(g Parameters Block(Return(1))) Method(h Parameters Block) Pair(get 1) i)))"
    );
    assert_eq!(
        ts("undefined; null; this.a; super(b); import(\"a\"); import.meta.env; new.target"),
        "Do(undefined) Do(null) Do(Access(this a)) Do(Call(super Arguments(b))) Do(Call(import Arguments(\"a\"))) Do(Access((import) env)) Do(new.target)"
    );
    assert_eq!(
        ts("({ a = 1 } = b); [a, b] = c"),
        "Do(Parenthesized(Assign(Object(Assign(a 1)) b))) Do(Assign(Array(a b) c))"
    );
    assert_eq!(ts("class {}"), "ClassExpression({})");
    assert_eq!(
        ts("x = class A extends B<C> { d = 1; e() {} }"),
        "Do(Assign(x ClassExpression(A B (Member(d 1) Method(e Parameters Block)))))"
    );
    assert_eq!(
        ts("label: for (;;) { break label }"),
        "(Block(break label))"
    );
}

#[test]
fn classes_interfaces_and_enums() {
    assert_eq!(
        ts("type A<T> = { a: any }; type = 1; type\nA"),
        "TypeAlias(A Type(Type(any))) Do(Assign(type 1)) Do(type) Do(A)"
    );
    assert_eq!(
        ts(
            "interface A<T> extends B<C>, d.E { a: any; readonly b?: C; c(d: any): void; [k: string]: any; (a): b; new (a): b; get x(): y }"
        ),
        "Interface(A B Access(d E) (Member(a Type(any)) Member(b Type) Signature(c Parameters(Parameter(d Type(any))) Type) Type(any) Parameters(Parameter(a)) Type Parameters(Parameter(a)) Type Signature(x Parameters Type)))"
    );
    assert_eq!(
        ts(
            "abstract class A<T> extends b.C<T> implements D, e.F { @x() a?: any = 1; static #b; private constructor(readonly c: D) { super() } static { f() } abstract g(): any; get h() { return 1 } get; static; async *i() {} [j]() {} 'k'() {} declare l: m; [n: string]: any }"
        ),
        "Class(A Access(b C) D Access(e F) (Member((Call(x Arguments)) a Type(any) 1) Member(#b) Method(constructor Parameters(Parameter(c Type)) Block(Do(Call(super Arguments)))) Block(Do(Call(f Arguments))) Signature(g Parameters Type(any)) Method(h Parameters Block(Return(1))) Member(get) Member(static) Method(i Parameters Block) Method(Property(j) Parameters Block) Method('k' Parameters Block) Member(l Type) Type(any)))"
    );
    assert_eq!(
        ts("enum A { b, 'c' = 1, d = \"e\" } const enum F { g }"),
        "Enum(A b 'c' d) Enum(F g)"
    );
    assert_eq!(
        ts("@a @b.c(d) class E { @f() g() {} @h i }"),
        "Class((a) (Call(Access(b c) Arguments(d))) E ((Call(f Arguments)) Method(g Parameters Block) Member((h) i)))"
    );
    assert_eq!(
        ts("@a export class B {}; export @c class D {}"),
        "Export((a) Class(B {})) Export(Class((c) D {}))"
    );
}

#[test]
fn functions_and_variables() {
    assert_eq!(
        ts(
            "function f<T extends (a: any) => b>(this: A, b?: B, { c = d }: C = {}, ...e: F[]): a is B {} function g(): void; async function* h() {} declare function i(): any;"
        ),
        "Function(f (Parameters(Parameter(a Type(any))) Type) Parameters(Parameter(this Type) OptionalParameter(b Type) Parameter((c d) Type {}) Parameter((e) Type)) Type Block) Signature(g Parameters Type) Function(h Parameters Block) (Signature(i Parameters Type(any)))"
    );
    assert_eq!(
        ts(
            "const a: A = b, [c, d = e] = f, { g: { h }, ...i } = j; let k!: K; var l; using m = n; let\no"
        ),
        "Variable(a Type b) Variable((c d e) f) Variable((g (h) i) j) Variable(k Type) Variable(l) Variable(m n) Variable(o)"
    );
    assert_eq!(
        ts(
            "namespace A.B { const c = 1 } module \"d\" { } declare module \"e\"; declare global { var f: any } namespace; module.a = b"
        ),
        "Space(A B Block(Variable(c 1))) (Block) (module \"e\";) (Block(Variable(f Type(any)))) Do(namespace) Do(Assign(Access(module a) b))"
    );
}

#[test]
fn statements() {
    assert_eq!(
        ts(
            "if (a) b; else { c } while (a) b; do { a } while (b) c; for (const a of b) c; for (let i = 0, j; i < j; i++) {} for (a in b) ; for await (x of y) {} for (var k in l) {} for (;;) {}"
        ),
        "(a Do(b) Block(Do(c))) (a Do(b)) (Block(Do(a)) b) Do(c) ForEach(a b Do(c)) (Variable(i 0) Variable(j) Compare(i j) (i) Block) ForEach(a b) ForEach(x y Block) ForEach(k l Block) (Block)"
    );
    assert_eq!(
        ts("switch (a) { case b: c; break; default: d }"),
        "(a b Do(c) break; Do(d))"
    );
    assert_eq!(
        ts("try { a } catch { } finally { b } try { } catch (e: any) { throw e }"),
        "(Block(Do(a)) Catch(Block) Block(Do(b))) (Block Catch(e Type(any) Block(Throw(e))))"
    );
}

#[test]
fn imports_and_exports() {
    assert_eq!(
        ts("import a, { b as c, type d, type as e, default as f } from \"g\""),
        "Import(a ImportSpecifier(b c) ImportSpecifier(d) ImportSpecifier(type e) ImportSpecifier(default f) \"g\")"
    );
    assert_eq!(
        ts(
            "import * as a from 'b'; import 'c'; import type D from 'd'; import type { E } from 'e'; import type from 'f'; import a = require('b'); import a = b.c"
        ),
        "Import(a 'b') Import('c') Import(D 'd') Import(ImportSpecifier(E) 'e') Import(type 'f') ImportEquals(a Call(require Arguments('b'))) ImportEquals(a Access(b c))"
    );
    assert_eq!(
        ts("import a from \"b\" with { type: \"json\" }"),
        "Import(a \"b\")"
    );
    assert_eq!(
        ts(
            "export * from 'a'; export * as b from 'c'; export { d, e as f } from 'g'; export { h }; export type { i } from 'j'"
        ),
        "Export('a') Export(b 'c') Export(ExportSpecifier(d) ExportSpecifier(e f) 'g') Export(ExportSpecifier(h)) Export(ExportSpecifier(i) 'j')"
    );
    assert_eq!(
        ts(
            "export default function () {} export default class A {} export default a => a; export default function b() {}"
        ),
        "Export(FunctionExpression(Parameters Block)) Export(Class(A {})) Export(Arrow(a a)) Export(Function(b Parameters Block))"
    );
    assert_eq!(
        ts(
            "export const a = 1; export type B = C; export = d; export as namespace E; export async function f() {}"
        ),
        "Export(Variable(a 1)) Export(TypeAlias(B Type)) Export(d) export as namespace E; Export(Function(f Parameters Block))"
    );
}

#[test]
fn types_leave_only_what_is_looked_for() {
    assert_eq!(
        ts("let a: (b: any) => c | any[]"),
        "Variable(a Type(Parameters(Parameter(b Type(any))) Type(any)))"
    );
    assert_eq!(
        ts("let a: { [K in keyof T as any]?: T[K] }"),
        "Variable(a Type(any))"
    );
    assert_eq!(
        ts("let a: [a: any, b?: any, ...c: any[]]"),
        "Variable(a Type(any any any))"
    );
    assert_eq!(
        ts("let a: A extends (infer B extends C)[] ? any : D"),
        "Variable(a Type(any))"
    );
    assert_eq!(
        ts("let a: typeof b.c.d<any>; let e: import('f').G<any>"),
        "Variable(a Type(Access(Access(b c) d) any)) Variable(e Type(Call(import Arguments('f')) any))"
    );
    assert_eq!(
        ts("let a: new (b: any) => c; let d: abstract new () => any"),
        "Variable(a Type(Parameters(Parameter(b Type(any))) Type)) Variable(d Type(Parameters Type(any)))"
    );
    assert_eq!(
        ts("let a: `x${any}`; let b: -1 | 'c' | null | unique symbol"),
        "Variable(a Type(Template(any))) Variable(b Type)"
    );
    assert_eq!(ts("let a: A<B<C<any>>>= d"), "Variable(a Type(any) d)");
    assert_eq!(
        ts("let a: asserts; function f(a): asserts a is any {} function g(a): asserts a {}"),
        "Variable(a Type) Function(f Parameters(Parameter(a)) Type(any) Block) Function(g Parameters(Parameter(a)) Type Block)"
    );
    assert_eq!(
        ts("let a: ({ b, c }: any) => d; let e: (F)[]; let f: any.b"),
        "Variable(a Type(Parameters(Parameter((b c) Type(any))) Type)) Variable(e Type) Variable(f Type)"
    );
    assert_eq!(ts("let a: ?string"), "Variable(a Type)");
    assert_eq!(
        ts("type A = (<T>() => T extends B ? 1 : 2) extends <T>() => T extends C ? 1 : 2 ? D : E"),
        "TypeAlias(A Type(<T> Parameters Type <T> Parameters Type))"
    );
}

#[test]
fn jsx() {
    assert_eq!(
        tsx("<a b=\"it's\" c={d} {...e} f-g h:i>don't {j} <k.l.m /> {/* n */}</a>"),
        "Do(Element(a Attribute(b \"it's\") Attribute(c d) Attribute(e) Attribute(f-g) Attribute(Property(h i)) j Element(Access(Access(k l) m))))"
    );
    assert_eq!(
        tsx("x = <></>; <T,>(a) => b; <T extends U>(a: T) => b"),
        "Do(Assign(x <></>)) Do(Arrow(<T,> Parameters(Parameter(a)) b)) Do(Arrow(<T extends U> Parameters(Parameter(a Type)) b))"
    );
    assert_eq!(
        tsx("a < b; f(<a>{b ? <c /> : `d${e}`}</a>)"),
        "Do(Compare(a b)) Do(Call(f Arguments(Element(a Choice(b Element(c) Template(e))))))"
    );
    assert_eq!(tsx("<a>{</a>"), "error on line 1");
    assert_eq!(tsx("<a>"), "error on line 1");
}

#[test]
fn what_is_not_typescript_is_an_error() {
    assert_eq!(ts("a b"), "error on line 1");
    assert_eq!(ts("\n\nfoo("), "error on line 3");
    assert_eq!(ts("`a${b"), "error on line 1");
    assert_eq!(ts("'a\n'"), "error on line 1");
    assert_eq!(ts("x = {"), "error on line 1");
    assert_eq!(ts("/a\n/"), "error on line 1");
    assert_eq!(ts("/* a"), "error on line 1");
    assert_eq!(ts("const"), "error on line 1");
    assert_eq!(ts("f(a,,b)"), "error on line 1");
    assert_eq!(ts("if a {}"), "error on line 1");
}
