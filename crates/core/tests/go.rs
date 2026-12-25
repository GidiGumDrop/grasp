//! The Go extractor and linker: facts checked by hand and random edits.

mod common;

use common::{Rng, check_incremental, everything, fresh_map, link_all};
use grasp_core::facts::{Facts, Patterns};
use grasp_core::program::Program;
use std::collections::BTreeMap;

const API: &[(&str, &str)] = &[
    ("go.mod", "module github.com/acme/api\n"),
    (
        "auth/server.go",
        "package auth

import (
    \"net/http\"
    \"reflect\"
)

type Store interface {
    Get(id string) error
}

type Server struct {
    name string
    Port int
}

func (s *Server) Handle(mux *http.ServeMux) error {
    mux.HandleFunc(\"/users/{id}\", nil)
    _ = reflect.TypeOf(s)
    err := s.check()
    if err != nil {
        return err
    }
    return nil
}

func (s *Server) check() error {
    panic(\"boom\")
}

func (Server) Kind() string {
    return \"api\"
}
",
    ),
    (
        "auth/server_test.go",
        "package auth

import \"testing\"

func TestServer(t *testing.T) {
    t.Equal(1, 1)
}
",
    ),
];

#[test]
fn go_modules_defs_and_visibility() {
    let facts = link_all(API);
    for f in [
        r#"module("github.com/acme/api/auth","auth/server.go",go)"#,
        r#"module("github.com/acme/api/auth","auth/server_test.go",go)"#,
        r#"def("github.com/acme/api/auth.Store",interface,"github.com/acme/api/auth",at("auth/server.go",8,0))"#,
        r#"def("github.com/acme/api/auth.Server",struct,"github.com/acme/api/auth",at("auth/server.go",12,0))"#,
        r#"def("github.com/acme/api/auth.Server.Handle",method,"github.com/acme/api/auth",at("auth/server.go",17,0))"#,
        r#"visibility("github.com/acme/api/auth.Server.Port",public)"#,
        r#"visibility("github.com/acme/api/auth.Server.name",package)"#,
        r#"visibility("github.com/acme/api/auth.Server.check",package)"#,
        r#"test("github.com/acme/api/auth.TestServer")"#,
        r#"asserts("github.com/acme/api/auth.TestServer",strong,1)"#,
        r#"raises("github.com/acme/api/auth.Server.check","panic",at("auth/server.go",28,0),plain)"#,
        r#"def("github.com/acme/api/auth.Server.Kind",method,"github.com/acme/api/auth",at("auth/server.go",31,0))"#,
    ] {
        assert!(facts.contains(f), "missing fact: {f}");
    }
}

#[test]
fn a_go_helper_that_takes_the_test_has_its_assertions() {
    let text = "package p
func check(t *testing.T, n int) { t.Run(\"x\", func(t *testing.T) { t.Fatal(n) }) }
func plain(err error) string { return err.Error() }
func TestMain(m *testing.M) { m.Run() }
func TestA(t *testing.T) { check(t, 1) }
";
    let facts = link_all(&[("go.mod", "module p\n"), ("a_test.go", text)]);
    for (fact, there) in [
        (r#"asserts("p.check",weak,1)"#, true),
        (r#"test("p.check")"#, false),
        (r#"asserts("p.plain",weak,1)"#, false),
        (r#"test("p.TestMain")"#, false),
        (r#"test("p.TestA")"#, true),
        (r#"word("Fatal","fatal")"#, true),
    ] {
        assert_eq!(facts.contains(fact), there, "{fact}");
    }
}

#[test]
fn go_incremental_matches_fresh() {
    let paths = ["go.mod", "pkg/a.go", "pkg/b.go", "pkg/a_test.go"];
    let mods = ["module example.com/one\n", "module example.com/two\n"];
    let bodies = [
        "package pkg\ntype S struct { X int }\nfunc (s *S) F() int { return s.X }\n",
        "package pkg\nfunc Helper() error { return nil }\n",
        "package pkg\nfunc TestH(t *T) { t.Equal(1, 1) }\n",
        "package (\n",
    ];
    for seed in 0..30u64 {
        let mut rng = Rng::new(seed);
        let mut files = BTreeMap::new();
        for &p in &paths {
            if rng.chance(0.8) {
                let s = if p == "go.mod" {
                    *rng.pick(&mods)
                } else {
                    *rng.pick(&bodies)
                };
                files.insert(p.to_string(), s.as_bytes().to_vec());
            }
        }
        let mut prog = Program::default();
        let mut live = Facts::new(everything(), Patterns::default());
        let irs = prog.irs(files.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
        let mut have = live
            .update(irs)
            .0
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(have, fresh_map(&files));
        for _ in 0..5 {
            let p = *rng.pick(&paths);
            if files.contains_key(p) && rng.chance(0.3) {
                files.remove(p);
            } else {
                let s = if p == "go.mod" {
                    *rng.pick(&mods)
                } else {
                    *rng.pick(&bodies)
                };
                files.insert(p.to_string(), s.as_bytes().to_vec());
            }
            check_incremental(&mut files, &mut prog, &mut live, &mut have);
        }
    }
}
