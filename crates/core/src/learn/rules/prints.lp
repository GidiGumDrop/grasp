rule("prints", warn).
title("prints", "The program does not print").
why("prints", "What is printed cannot be filtered, searched or turned off, and is mostly left over from debugging.").
fix("prints", "Remove it, or use the logger.").
applies("prints", "*").

doing("print", At) :- call(At, _, _, ("println!";"eprintln!")).
doing("print", At) :- target(At, ("builtins.print";"fmt.Println";"fmt.Printf";"fmt.Print")).
doing("print", At) :- on(At, "console"), call(At, _, _, ("log";"debug")).
