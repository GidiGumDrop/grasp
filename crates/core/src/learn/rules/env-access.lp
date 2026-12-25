rule("env-access", warn).
title("env-access", "Environment variables are read in one place").
why("env-access", "Read anywhere, nobody can say what the program needs to be set, or what happens when it is not.").
fix("env-access", "Read the variable where the others are read, and pass the value on.").
applies("env-access", "*").

doing("env", At) :- target(At, ("os.getenv";"os.environ.get";"os.Getenv";"os.LookupEnv";"std.env.var";"std.env.var_os")).
doing("env", At) :- access(_, _, "environ", "os", At).
doing("env", At) :- ref(F, "os.environ", _), def(F, _, _, At).
doing("env", at(P,1,0)) :- ref(M, "os.environ", _), module(M, P, _).
doing("env", At) :- access(_, _, "env", ("process";"import.meta"), At).
