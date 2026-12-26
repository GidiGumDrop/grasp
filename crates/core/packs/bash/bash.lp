% Shell scripts.

rule("no-remote-scripts", warn).
title("no-remote-scripts", "A download is not run unread").
why("no-remote-scripts", "Whoever can change the page, or the traffic, runs what they like here. A download that breaks off runs half a script.").
fix("no-remote-scripts", "Use the package manager, or download to a file, compare its checksum with a known one, and run that.").
applies("no-remote-scripts", "*.sh").

download(S) :- target(S, ("curl";"wget")), own_call(S, _).
runs_text(S) :- target(S, ("sh";"bash";"dash";"zsh";"ksh";"eval";"source";"python";"python3";"node";"perl";"ruby")), own_call(S, _).
scope("no-remote-scripts", M) :- module(M, _, bash).
% `curl .. | sh`, also with one command between them.
violation("no-remote-scripts", O, S) :- runs_text(S), chain(S, D), download(D), own_call(S, O).
violation("no-remote-scripts", O, S) :- runs_text(S), chain(S, X), chain(X, D), download(D), own_call(S, O).
% `bash -c "$(curl ..)"`
violation("no-remote-scripts", O, S) :- runs_text(S), arg(S, _, result(D)), download(D), own_call(S, O).

rule("quoted-rm", error).
title("quoted-rm", "What rm -r removes is in quotes").
why("quoted-rm", "Unquoted, a path with a space in it is two paths, and rm removes both.").
fix("quoted-rm", "Write rm -r \"$dir\". For all that is in it: rm -r \"${dir:?}\"/*").
applies("quoted-rm", "*.sh").

scope("quoted-rm", M) :- module(M, _, bash).
violation("quoted-rm", O, S) :- target(S, "rm"), arg(S, ("-r";"-R";"--recursive"), _), unquoted(S, _), own_call(S, O).

rule("no-lost-failures", warn).
title("no-lost-failures", "A declaration does not hide that a command failed").
why("no-lost-failures", "`local x=$(cmd)` succeeds whatever cmd did, even under set -e, and an `exit` in there ends nothing. The script goes on with an empty value.").
fix("no-lost-failures", "Declare first, then assign: `local x` and `x=$(cmd)`. Add `|| return` where set -e is off.").
applies("no-lost-failures", "*.sh").

declares(("local";"declare";"typeset";"readonly";"export")).
% Commands with nothing to show when they fail, and functions that mean to end the script.
must_work(("mktemp";"curl";"wget")).
must_work(F) :- def(F, function, M, _), module(M, _, bash), call(S, F, _, "exit"), arg(S, 0, str(N)), N != "0".
scope("no-lost-failures", M) :- module(M, _, bash).
violation("no-lost-failures", O, W) :- target(S, D), declares(D), arg(S, _, result(W)), target(W, F), must_work(F), not dry_run(W), own_call(W, O).
dry_run(W) :- target(W, "mktemp"), arg(W, ("-u";"--dry-run"), _).
