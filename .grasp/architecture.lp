% How the pipeline fits together: source -> IR -> facts -> rules -> verdicts.

rule("ir-is-pure", error).
title("ir-is-pure", "The parsers depend on nothing but the file they parse").
why("ir-is-pure", "IR depends only on file content. If parsing reads the clock, the environment, other files or hash seeds, results become non-deterministic and uncacheable.").
fix("ir-is-pure", "Keep the extractor crates (grasp_ir, grasp_syntax, grasp_python, grasp_rust, grasp_typescript, grasp_go) off std::fs, std::env, std::time, std::process and std::net. Anything that needs other files belongs in the linker.").
applies("ir-is-pure", "crates/ir/*.rs").
applies("ir-is-pure", "crates/syntax/*.rs").
applies("ir-is-pure", "crates/python/*.rs").
applies("ir-is-pure", "crates/rust/*.rs").
applies("ir-is-pure", "crates/typescript/*.rs").
applies("ir-is-pure", "crates/go/*.rs").

parser(M) :- rs_lib(M), within(M,("grasp_ir";"grasp_syntax";"grasp_python";"grasp_rust";"grasp_typescript";"grasp_go")).
impure_use("std.fs"). impure_use("std.env"). impure_use("std.time"). impure_use("std.process").
impure_use("std.net"). impure_use("std.os").
impure_call("std.fs.read"). impure_call("std.fs.read_to_string"). impure_call("std.fs.read_dir").
impure_call("std.fs.metadata"). impure_call("std.fs.canonicalize"). impure_call("std.fs.File.open").
impure_call("std.env.var"). impure_call("std.env.vars"). impure_call("std.env.args").
impure_call("std.env.current_dir"). impure_call("std.time.SystemTime.now").
impure_call("std.time.Instant.now"). impure_call("std.process.Command.new").
scope("ir-is-pure", M) :- parser(M), module(M,_,_).
violation("ir-is-pure", M, At) :- parser(M), module(M,_,rust), imports(M,T,At,_), impure_use(T).
violation("ir-is-pure", M, At) :- parser(M), module(M,_,rust), import_source(M,T,At), impure_use(T).
violation("ir-is-pure", O, S) :- call(S,O,_,_), target(S,T), impure_call(T), def(O,_,M,_), parser(M).
violation("ir-is-pure", O, S) :- call(S,O,_,_), arg(S,_,ref(T)), impure_call(T), def(O,_,M,_), parser(M).

rule("library-is-quiet", error).
title("library-is-quiet", "Only the command line prints, reads arguments or exits").
why("library-is-quiet", "Sessions, the server and tests use the rest as a library. Output and exit codes are the command line's contract and change in one place.").
fix("library-is-quiet", "Return the value or an error, and let grasp_core.main or grasp_core.serve print it or turn it into an exit code.").
applies("library-is-quiet", "crates/*.rs").

terminal_module("grasp_core.main"). terminal_module("grasp_core.serve").
terminal("std.println"). terminal("std.eprintln"). terminal("std.print"). terminal("std.eprint").
terminal("std.dbg"). terminal("std.process.exit"). terminal("std.process.abort").
terminal("std.io.stdout"). terminal("std.io.stderr"). terminal("std.io.stdin"). terminal("std.env.args").
quiet(M) :- lib(M), not terminal_module(M).
scope("library-is-quiet", M) :- quiet(M).
violation("library-is-quiet", O, S) :- call(S,O,_,_), target(S,T), terminal(T), def(O,_,M,_), quiet(M).
