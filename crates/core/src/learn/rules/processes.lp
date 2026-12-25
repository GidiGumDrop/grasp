rule("processes", error).
title("processes", "Other programs are started only where they are already").
why("processes", "Every place that starts a program needs the same care with arguments, failures and time limits, and is one more to secure.").
fix("processes", "Use what is there already for running programs. If this really is a new kind of place, add an only_in fact in learned.lp.").
applies("processes", "*").

doing("process", At) :- target(At, ("subprocess.run";"subprocess.Popen";"subprocess.call";"subprocess.check_call";"subprocess.check_output";"os.system")).
doing("process", At) :- target(At, ("asyncio.create_subprocess_exec";"asyncio.create_subprocess_shell")).
doing("process", At) :- target(At, ("child_process.spawn";"child_process.exec";"child_process.execFile";"child_process.execSync";"child_process.spawnSync";"child_process.execFileSync";"child_process.fork")).
doing("process", At) :- arg(At, _, ref(("child_process.exec";"child_process.execFile"))).
doing("process", At) :- target(At, ("os/exec.Command";"os/exec.CommandContext";"std.process.Command.new";"tokio.process.Command.new")).
