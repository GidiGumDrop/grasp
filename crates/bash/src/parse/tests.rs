//! What the parser makes of a script, shown as `Kind(child ..)` with each leaf's text.

use super::{Kind, Node, parse};

fn show(n: Node<'_>) -> String {
    let kids: Vec<String> = n.children().map(show).collect();
    match kids.is_empty() {
        true => n.text().to_string(),
        false => format!("{:?}({})", n.kind(), kids.join(" ")),
    }
}

fn script(src: &str) -> String {
    let tree = parse(src).map_err(|line| format!("error on line {line}"));
    let shown = tree.map(|t| t.root().children().map(show).collect::<Vec<_>>());
    shown.map_or_else(|error| error, |all| all.join(" "))
}

#[test]
fn trees() {
    for (src, want) in [
        ("rm -f x # gone", "Command(Word(rm) Word(-f) Word(x))"),
        (
            "a=1 b=\"$c\" d",
            "Command(Assign(a Word(1)) Assign(b Word(Double(Variable(c)))) Word(d))",
        ),
        (
            "a | b && ! c",
            "And(Pipeline(Command(Word(a)) Command(Word(b))) Not(Command(Word(c))))",
        ),
        ("x() { y; }", "Function(x Group(List(Command(Word(y)))))"),
        (
            "cat <<E\n$x\nE\nnext",
            "Command(Word(cat) Redirect(<< Word(E))) Heredoc(Variable(x) \n) Command(Word(next))",
        ),
    ] {
        assert_eq!(script(src), want, "{src}");
    }
}

/// Each of these is one that `bash -n` accepts.
#[test]
fn what_bash_accepts() {
    for src in [
        "",
        "\n\n",
        "if a; then b; elif c; then d; else e; fi",
        "for x in a b; do c; done; for ((i=0; i<3; i++)); do :; done",
        "for x; do echo $x; done",
        "select x in a b; do break; done",
        "while read -r x; do y; done < <(z)",
        "until a; do b; done 2>&1 | c",
        "case $x in a|b) c;; (d) e;& *) f;;& esac",
        "case in in in) ;; esac",
        "[[ $x =~ ^(a|b)[[:space:]]+$ && ! -f \"$y\" ]]",
        "[[ ( a < b ) || c ]]",
        "(( x = y << 2, z > 1 ))",
        "((a); (b))",
        "echo $((1 + (2 * 3))) $[4 + 5] ${#x} ${!x} ${x[@]} ${x[$i]}",
        "echo ${x:-\"a b\"} ${x%%*.} ${x//\\//_} ${x:1:2} ${x^^} ${x@Q}",
        "echo \"$(echo \"$(echo \")\")\")\"",
        "echo `echo \\`echo a\\``",
        "x=(a [2]=b $(c)\n  # said\n  d)",
        "x+=(a) y[1]=2 z=",
        "theme_list=\\\n(a b)",
        "function f { :; }; function g() ( : ); h-i:j() { :; }",
        "cat <<A <<-'B'\na\nA\n\t$(not run\n\tB\n",
        "cat <<\"E O F\"\n`\nE O F\n",
        "x=$(cat <<E\n)\nE\n)",
        "a &>b 2>&1 >&2 {fd}>c <<<\"d\" >|e <>f",
        "a & b; wait\n",
        "coproc x { a; }; coproc b",
        "echo {a,b}{1..3} a#b $'\\'' $\"c\" \\\n  d",
        "time -p a; ! b",
        "{ a; } > b; (c) < d",
        "if a; then b; fi | c && d ||\n\n e",
        "echo done fi then if",
        "alias x='y'; test ! -e x -o -f y",
    ] {
        assert!(parse(src).is_ok(), "{src}: {}", script(src));
    }
}

/// Each of these is one that `bash -n` refuses, with the line it says that of.
#[test]
fn what_bash_refuses() {
    for (src, line) in [
        ("a\nif b; then\nc\n", 4),
        ("a\n)", 2),
        ("fi", 1),
        ("a && && b", 1),
        ("case x in a) b", 1),
        ("x() ", 1),
        ("[[ a", 1),
        ("a | | b", 1),
        ("{ a", 1),
        ("for in; do a; done; done", 1),
    ] {
        assert_eq!(script(src), format!("error on line {line}"), "{src}");
    }
}

#[test]
fn a_script_is_over_where_it_exits() {
    assert_eq!(
        script("exit 0\n\x01 an ( archive"),
        "Command(Word(exit) Word(0))"
    );
    assert_eq!(script("f() {\nexit 0\n( a"), "error on line 3");
}

#[test]
fn tests_of_bats_have_any_name() {
    for (src, name) in [
        ("@test \"adds up\" {\n  run x\n}", "\"adds up\""),
        ("\t@test  $'a' \"b {c}\"\t{ x; } ", "$'a' \"b {c}\""),
        ("@test no quotes {:;}", "no quotes"),
        ("@test \"in\" { cat; } <<E\nx\nE", "\"in\""),
    ] {
        let tree = parse(src);
        let tree = tree.as_ref().map(|t| t.root().first());
        let test = tree.ok().flatten().filter(|n| n.kind() == Kind::BatsTest);
        let found = test.and_then(|n| n.first()).map(Node::text);
        assert_eq!(found, Some(name), "{src}: {}", script(src));
    }
}
