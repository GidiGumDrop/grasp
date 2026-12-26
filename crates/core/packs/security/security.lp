% Mistakes that open a hole. Each one is reported where the dangerous call is.

rule("no-eval", error).
title("no-eval", "Text is not run as code").
why("no-eval", "Whoever controls the text controls the program.").
fix("no-eval", "Parse the text (json.loads, ast.literal_eval, JSON.parse), or choose from a table of functions.").
applies("no-eval", "*").

scope("no-eval", M) :- module(M, _, _).
% In a shell `eval "$(ssh-agent)"` is how a program hands over its settings.
violation("no-eval", O, at(P,L,N)) :- dynamic(at(P,L,N), eval), own_call(at(P,L,N), O), not module(_, P, bash).

rule("no-shell-injection", error).
title("no-shell-injection", "Shell commands are not put together from values").
why("no-shell-injection", "A value with a `;` or a `$(...)` in it runs a command of its own.").
fix("no-shell-injection", "Pass the program and its arguments as a list, without a shell.").
applies("no-shell-injection", "*").

with_shell(("subprocess.run";"subprocess.call";"subprocess.check_call";"subprocess.check_output";"subprocess.Popen")).
always_shell(("os.system";"os.popen";"subprocess.getoutput";"asyncio.create_subprocess_shell")).
always_shell(("child_process.exec";"child_process.execSync")).
scope("no-shell-injection", M) :- module(M, _, _).
violation("no-shell-injection", O, S) :- target(S, T), with_shell(T), arg(S, "shell", int(1)), not arg(S, 0, str(_)), own_call(S, O).
violation("no-shell-injection", O, S) :- target(S, T), always_shell(T), not arg(S, 0, str(_)), own_call(S, O).

rule("no-unsafe-deserialization", error).
title("no-unsafe-deserialization", "Data is not loaded in a format that can run code").
why("no-unsafe-deserialization", "Loading a pickle or an unrestricted YAML file runs whatever its author put in it.").
fix("no-unsafe-deserialization", "Use JSON, or yaml.safe_load.").
applies("no-unsafe-deserialization", "*.py").

runs_code(("pickle.load";"pickle.loads";"marshal.load";"marshal.loads";"dill.load";"dill.loads";"yaml.unsafe_load";"yaml.full_load")).
scope("no-unsafe-deserialization", M) :- module(M, _, _).
violation("no-unsafe-deserialization", O, S) :- target(S, T), runs_code(T), own_call(S, O).
violation("no-unsafe-deserialization", O, S) :- target(S, "yaml.load"), not arg(S, "Loader", _), not arg(S, 1, _), own_call(S, O).

rule("no-disabled-tls", error).
title("no-disabled-tls", "Certificate checks stay on").
why("no-disabled-tls", "Without them anyone on the network can read and change the traffic.").
fix("no-disabled-tls", "Remove `verify=False` or `-k`. For a private authority, pass its certificate file.").
applies("no-disabled-tls", "*.py").
applies("no-disabled-tls", "*.sh").

scope("no-disabled-tls", M) :- module(M, _, _).
violation("no-disabled-tls", O, S) :- arg(S, "verify", int(0)), call(S, _, _, ("get";"post";"put";"patch";"delete";"head";"request";"Client";"AsyncClient")), own_call(S, O).
violation("no-disabled-tls", O, S) :- target(S, "ssl._create_unverified_context"), own_call(S, O).
violation("no-disabled-tls", O, S) :- target(S, "curl"), arg(S, ("-k";"--insecure"), _), own_call(S, O).
violation("no-disabled-tls", O, S) :- target(S, "wget"), arg(S, "--no-check-certificate", _), own_call(S, O).

rule("no-guessable-secrets", error).
title("no-guessable-secrets", "Tokens and passwords do not come from a predictable generator").
why("no-guessable-secrets", "The next value of an ordinary random generator can be worked out from the last few.").
fix("no-guessable-secrets", "Use the secrets module in Python, crypto.randomBytes in Node, crypto/rand in Go.").
applies("no-guessable-secrets", "*").

guessable(("random.choice";"random.choices";"random.randint";"random.randrange";"random.random";"random.getrandbits")).
guessable(("Math.random";"math/rand.Intn";"math/rand.Int";"math/rand/v2.IntN";"math/rand/v2.N")).
secret_word(("token";"secret";"password";"passwd";"otp";"nonce";"csrf";"salt";"apikey")).
scope("no-guessable-secrets", M) :- module(M, _, _).
violation("no-guessable-secrets", O, S) :- target(S, T), guessable(T), own_call(S, O), named(O, N), word(N, W), secret_word(W).

rule("no-weak-hash", warn).
title("no-weak-hash", "Passwords and tokens are not hashed with MD5 or SHA-1").
why("no-weak-hash", "Both are broken, and fast enough to try billions of guesses a second.").
fix("no-weak-hash", "Use argon2 or bcrypt for passwords, SHA-256 for tokens and signatures.").
applies("no-weak-hash", "*").

weak_hash(("hashlib.md5";"hashlib.sha1";"crypto/md5.Sum";"crypto/md5.New";"crypto/sha1.Sum";"crypto/sha1.New")).
secret_site(S) :- own_call(S, O), named(O, N), word(N, W), secret_word(W).
secret_site(S) :- arg(S, 0, unknown), own_call(S, O), param(O, _, N), word(N, W), secret_word(W).
secret_site(S) :- arg(S, 0, ref(V)), named(V, N), word(N, W), secret_word(W).
scope("no-weak-hash", M) :- module(M, _, _).
violation("no-weak-hash", O, S) :- target(S, T), weak_hash(T), secret_site(S), own_call(S, O).
violation("no-weak-hash", O, S) :- call(S, _, _, "createHash"), arg(S, 0, str(("md5";"sha1"))), secret_site(S), own_call(S, O).
