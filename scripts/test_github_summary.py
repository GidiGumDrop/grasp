#!/usr/bin/env python3
"""Offline automated tests for scripts/github_summary.py and action.yml."""

from __future__ import annotations

import io
import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
REPO_ROOT = SCRIPTS_DIR.parent
sys.path.insert(0, str(SCRIPTS_DIR))

import github_summary as gs  # noqa: E402


def _sample_report(**overrides: object) -> dict[str, object]:
    base: dict[str, object] = {
        "exit": 0,
        "new": [],
        "accepted": 0,
        "fixed": 0,
        "unknown": [],
        "vacuous": [],
        "not_run": [],
        "parse_errors": [],
        "missing_externals": [],
        "warnings": [],
        "scope": {"no-eval": 12, "no-print": 8},
        "timings": {
            "parse": 0.041,
            "facts": 0.062,
            "rules": 0.014,
            "read": 0.003,
            "n_facts": 4200,
            "n_parsed": 19,
        },
    }
    base.update(overrides)
    return base


class ActionYamlSecurityTests(unittest.TestCase):
    def test_action_yml_has_no_shell_expression_interpolation(self) -> None:
        text = (REPO_ROOT / "action.yml").read_text(encoding="utf-8")
        lines = text.splitlines()
        in_run = False
        run_indent = 0
        interpolated: list[tuple[int, str]] = []
        for idx, line in enumerate(lines, start=1):
            stripped = line.lstrip(" ")
            indent = len(line) - len(stripped)
            if in_run:
                if stripped and indent <= run_indent:
                    in_run = False
                else:
                    if "${{" in line:
                        interpolated.append((idx, line))
                    continue
            if re.match(r"^run:\s*[|>]", stripped):
                in_run = True
                run_indent = indent
            elif stripped.startswith("run:") and "${{" in stripped:
                interpolated.append((idx, line))
        self.assertEqual(
            interpolated,
            [],
            f"Found expression interpolation in action.yml run block: {interpolated}",
        )

    def test_action_yml_preserves_existing_inputs_and_outputs(self) -> None:
        text = (REPO_ROOT / "action.yml").read_text(encoding="utf-8")
        for required_input in (
            "version:",
            "rules:",
            "base:",
            "profile:",
            "format:",
            "sarif-file:",
            "facts:",
            "cache:",
            "root:",
            "summary:",
            "annotations:",
            "max-annotations:",
        ):
            self.assertIn(f"  {required_input}", text)
        self.assertIn("outputs:\n  exit-code:", text)
        self.assertIn('python3 "$ACTION_PATH/scripts/github_summary.py" run', text)


class SanitizationAndPathTests(unittest.TestCase):
    def test_resolve_repo_path_validates_and_normalizes(self) -> None:
        self.assertEqual(gs.resolve_repo_path("src/app.py"), "src/app.py")
        self.assertEqual(gs.resolve_repo_path("./src/app.py"), "src/app.py")
        self.assertEqual(gs.resolve_repo_path(r"src\nested\app.py"), "src/nested/app.py")
        self.assertEqual(
            gs.resolve_repo_path("src/app.py", root="services/api"),
            "services/api/src/app.py",
        )
        self.assertEqual(
            gs.resolve_repo_path("src/app.py", root="/repo/pkg", workspace="/repo"),
            "pkg/src/app.py",
        )

    def test_resolve_repo_path_rejects_unsafe_paths(self) -> None:
        unsafe = [
            "",
            "../secret.py",
            "src/../../secret.py",
            "/etc/passwd",
            "C:/Windows/win.ini",
            "src/bad\nline.py",
            "src/bad\rline.py",
            "src/bidi\u202e.py",
        ]
        for path in unsafe:
            self.assertIsNone(gs.resolve_repo_path(path), f"Expected None for {path!r}")
        self.assertIsNone(gs.resolve_repo_path("src/app.py", root="../outside"))

    def test_untrusted_strings_cannot_inject_workflow_commands_or_markdown(self) -> None:
        evil_finding = {
            "rule": "evil`rule|name\n::add-mask::secret",
            "severity": "error",
            "title": "Bad <script>alert(1)</script> [phish](https://evil.test) | pipe",
            "why": "</details><img src=x onerror=alert(1)> ![pixel](https://evil.test/p.png)",
            "fix": "Run `fix` \x1b[31mred\x1b[0m \u202ebidi\n::error::spoofed",
            "subject": "('field', 'C', ('', 'x|y', 'a`b'))",
            "path": "../outside/file,1:2%3\n::warning::injected.py",
            "line": 42,
            "snippet": "x = `a` | `b` </details>\n::stop-commands::end",
        }
        report = _sample_report(
            exit=1,
            new=[evil_finding],
            warnings=["warn <script>x</script>\n::error::from-warning"],
            parse_errors=["../bad.py: syntax\n::error::from-parse"],
        )
        ctx = gs.RunContext(profile="strict", base="origin/main")
        ann = gs.render_annotations(report, 1, ctx)
        self.assertGreaterEqual(len(ann.lines), 1)
        for line in ann.lines:
            self.assertNotIn("\n", line)
            self.assertNotIn("\r", line)
            self.assertTrue(
                line.startswith(("::error ", "::warning ", "::notice ")),
                f"Unexpected annotation prefix: {line!r}",
            )
            self.assertNotIn("\x1b", line)
            self.assertNotIn("\u202e", line)
        # Unsafe path must not produce a file= property.
        self.assertNotIn("file=", ann.lines[0])
        # Percent, colon, comma in title must be property-escaped.
        self.assertNotIn("::add-mask::", ann.lines[0].split("::", 2)[1])

        summary = gs.render_markdown_summary(report, 1, ctx, annotations_result=ann)
        self.assertNotIn("<script>", summary)
        self.assertNotIn("<img ", summary)
        self.assertNotIn("\x1b", summary)
        self.assertNotIn("\u202e", summary)
        # Markdown links/images must be escaped so they cannot render as links.
        self.assertNotIn("[phish](https://evil.test)", summary)
        self.assertNotIn("![pixel](https://evil.test/p.png)", summary)
        # Closing details tag from untrusted why must be escaped; only one standalone </details> line exists,
        # while the snippet's </details> is safely fenced inside a double-backtick code span.
        self.assertEqual(
            sum(1 for line in summary.splitlines() if line.strip() == "</details>"),
            1,
        )
        self.assertIn("&lt;/details&gt;", summary)
        self.assertIn("``x = `a` \\| `b` </details> ::stop-commands::end``", summary)
        self.assertIn("&lt;script&gt;", summary)

    def test_safe_log_line_neutralizes_leading_workflow_commands(self) -> None:
        self.assertFalse(gs.safe_log_line("::error::fake").lstrip().startswith("::"))
        self.assertFalse(gs.safe_log_line("   ::stop-commands::abc").lstrip().startswith("::"))
        # Normal Rust paths with :: mid-line stay untouched.
        self.assertEqual(gs.safe_log_line("  src/lib.rs:4  std::io::Write"), "  src/lib.rs:4  std::io::Write")

    def test_failure_summary_escapes_fence_breakout(self) -> None:
        stderr = "error: broken rule\n~~~~\n<script>alert(1)</script>\n\x1b[31mboom\x1b[0m"
        md = gs.render_failure_summary(2, stderr, gs.RunContext())
        self.assertIn("~~~~~text\n", md)
        self.assertNotIn("\x1b", md)
        self.assertIn("exit 2", md)

    def test_readable_subject_matches_grasp_terms(self) -> None:
        self.assertEqual(gs.readable_subject("a.b.f"), "a.b.f")
        self.assertEqual(gs.readable_subject("('', 'a.b', 3)"), "a.b, 3")
        self.assertEqual(
            gs.readable_subject("('field', 'C', ('', 'x', \"it's\"))"),
            "field(C, x, it's)",
        )
        self.assertEqual(gs.readable_subject("('at', 'a.py', 4, 1)"), "a.py:4")
        self.assertEqual(gs.readable_subject("('', 'unterminated"), "('', 'unterminated")


class SummaryAndAnnotationRenderTests(unittest.TestCase):
    def test_long_subjects_are_cut_after_they_are_read(self) -> None:
        name = "a" * 300
        shown = gs.readable_subject(f"('','{name}','eval')")
        self.assertTrue(shown.startswith("aaa"), shown)
        self.assertLessEqual(len(shown), gs.MAX_SNIPPET_CHARS)

    def test_what_a_change_took_out_is_not_annotated_where_other_code_is_now(self) -> None:
        gone = {
            "rule": "no-removal", "severity": "error", "title": "Kept", "why": "", "fix": "",
            "subject": "f", "path": "src/a.py", "line": 7, "snippet": "def f():", "old": True,
        }
        report = _sample_report(exit=1, new=[gone])
        [line] = gs.render_annotations(report, 1, gs.RunContext()).lines
        self.assertNotIn("file=", line)
        self.assertIn("src/a.py:7 (before this change)", line)
        self.assertIn("before this change", gs.render_markdown_summary(report, 1, gs.RunContext()))
        self.assertIn("before this change", gs.render_text_report(report, 1, gs.RunContext()))

    def test_parse_errors_are_annotated_at_their_line(self) -> None:
        report = _sample_report(exit=2, parse_errors=["src/a.py: SyntaxError: line 12"])
        [line] = gs.render_annotations(report, 2, gs.RunContext()).lines
        self.assertIn("file=src/a.py,line=12", line)

    def test_a_file_that_cannot_be_read_is_no_violation(self) -> None:
        with redirect_stderr(io.StringIO()):
            code = gs.main(["render", "--input", "/nonexistent/report.json"])
        self.assertEqual(code, 2)

    def test_rich_summary_includes_all_required_sections(self) -> None:
        report = _sample_report(
            exit=1,
            accepted=14,
            fixed=3,
            new=[
                {
                    "rule": "no-unused-fn",
                    "severity": "warn",
                    "title": "Unused helper function",
                    "why": "Dead code confuses readers.",
                    "fix": "Remove the unused function.",
                    "subject": "app.helper",
                    "path": "src/util.py",
                    "line": 12,
                    "snippet": "def helper():",
                },
                {
                    "rule": "no-eval",
                    "severity": "error",
                    "title": "Never call eval()",
                    "why": "Dynamic evaluation allows arbitrary code execution.",
                    "fix": "Use ast.literal_eval() instead.",
                    "subject": "app.load",
                    "path": "src/app.py",
                    "line": 27,
                    "snippet": "return eval(raw)",
                },
            ],
            unknown=[
                {
                    "rule": "no-dynamic-import",
                    "severity": "error",
                    "title": "Imports must be static",
                    "why": "",
                    "fix": "",
                    "subject": "app.plugin",
                    "path": "src/plugin.py",
                    "line": 9,
                    "snippet": "importlib.import_module(name)",
                }
            ],
            not_run=["no-deleted-tests", "no-weakened-tests"],
            warnings=["external facts commit abc1234 differs from HEAD"],
        )
        ctx = gs.RunContext(profile="balanced", root="pkg")
        ann = gs.render_annotations(report, 1, ctx)
        md = gs.render_markdown_summary(report, 1, ctx, annotations_result=ann)

        # Verdict, severity, findings, locations, remediation, baseline, timing, diagnostics.
        self.assertIn("## grasp check: Failed (`exit 1`)", md)
        self.assertIn("2 (`1` error, `1` warning)", md)
        self.assertIn("14 accepted, 3 fixed", md)
        self.assertIn("0.12s (parse 0.04s, facts 0.06s, rules 0.01s, read 0.00s)", md)
        self.assertIn("19 files, 4,200 facts", md)
        self.assertIn("`pkg/src/app.py:27`", md)
        self.assertIn("Use ast.literal\\_eval\\(\\) instead.", md)
        self.assertIn("Dynamic evaluation allows arbitrary code execution.", md)
        self.assertIn("### Baseline", md)
        self.assertIn("Fixed baseline entries:** 3", md)
        self.assertIn("### Skipped & undecided diagnostics", md)
        self.assertIn("Undecided places (1, non-blocking (reported))", md)
        self.assertIn("`pkg/src/plugin.py:9`", md)
        self.assertIn("Skipped differential rules (2)", md)
        self.assertIn("`no-deleted-tests`", md)
        self.assertIn("Warnings (1)", md)

        # Errors must appear before warnings in summary.
        self.assertLess(md.index("no-eval"), md.index("no-unused-fn"))

        # Annotations: error, warning, notice with repo-relative paths.
        self.assertEqual(len(ann.lines), 3)
        self.assertTrue(ann.lines[0].startswith("::error file=pkg/src/app.py,line=27,title=grasp [no-eval]::"))
        self.assertTrue(ann.lines[1].startswith("::warning file=pkg/src/util.py,line=12,title=grasp [no-unused-fn]::"))
        self.assertTrue(ann.lines[2].startswith("::notice file=pkg/src/plugin.py,line=9,title=grasp undecided [no-dynamic-import]::"))

    def test_undecided_and_broken_rule_diagnostics(self) -> None:
        report = _sample_report(
            exit=3,
            unknown=[
                {
                    "rule": "strict-rule",
                    "severity": "error",
                    "title": "Must resolve",
                    "why": "",
                    "fix": "",
                    "subject": "m.f",
                    "path": "m.py",
                    "line": 5,
                    "snippet": "getattr(x, y)()",
                }
            ],
            missing_externals=["vuln"],
        )
        ctx = gs.RunContext(profile="strict")
        ann = gs.render_annotations(report, 3, ctx)
        md = gs.render_markdown_summary(report, 3, ctx, annotations_result=ann)
        self.assertIn("## grasp check: Undecided (`exit 3`)", md)
        self.assertIn("blocking (`exit 3`)", md)
        self.assertIn("Missing external facts (1)", md)
        self.assertIn("`vuln`", md)
        self.assertTrue(any(l.startswith("::warning ") and "missing-external" in l for l in ann.lines))
        self.assertTrue(any(l.startswith("::warning file=m.py,line=5") for l in ann.lines))

        broken = _sample_report(
            exit=2,
            vacuous=["orphan-rule"],
            parse_errors=["src/broken.py: unexpected EOF"],
        )
        ann2 = gs.render_annotations(broken, 2, ctx)
        md2 = gs.render_markdown_summary(broken, 2, ctx, annotations_result=ann2)
        self.assertIn("## grasp check: Error (`exit 2`)", md2)
        self.assertIn("Vacuous rules (1)", md2)
        self.assertIn("`orphan-rule`", md2)
        self.assertIn("Parse errors (1)", md2)
        self.assertTrue(any(l.startswith("::error file=src/broken.py") for l in ann2.lines))
        self.assertTrue(any("grasp vacuous [orphan-rule]" in l for l in ann2.lines))

    def test_annotation_caps_and_summary_size_bounds(self) -> None:
        findings = [
            {
                "rule": "r-err",
                "severity": "error",
                "title": "Error title",
                "why": "Why text",
                "fix": "Fix text",
                "subject": f"m.f{i}",
                "path": f"src/f{i}.py",
                "line": i + 1,
                "snippet": f"bad({i})",
            }
            for i in range(15)
        ] + [
            {
                "rule": "r-warn",
                "severity": "warn",
                "title": "Warn title",
                "why": "Why warn",
                "fix": "Fix warn",
                "subject": f"m.w{i}",
                "path": f"src/w{i}.py",
                "line": i + 1,
                "snippet": f"warn({i})",
            }
            for i in range(12)
        ]
        report = _sample_report(exit=1, new=findings)
        ctx = gs.RunContext()
        # Default cap 20, max 10 per level -> 10 errors + 10 warnings = 20 total, 7 omitted.
        ann = gs.render_annotations(report, 1, ctx, max_annotations=20)
        self.assertEqual(len(ann.lines), 20)
        self.assertEqual(sum(1 for l in ann.lines if l.startswith("::error ")), 10)
        self.assertEqual(sum(1 for l in ann.lines if l.startswith("::warning ")), 10)
        self.assertEqual(ann.omitted, 7)

        # Tight cap prioritizes errors first.
        ann_small = gs.render_annotations(report, 1, ctx, max_annotations=4)
        self.assertEqual(len(ann_small.lines), 4)
        self.assertTrue(all(l.startswith("::error ") for l in ann_small.lines))

        md = gs.render_markdown_summary(
            report, 1, ctx, annotations_result=ann, max_findings_per_rule=5, max_total_findings=8
        )
        self.assertIn("more finding(s)", md)
        self.assertIn("emitted 20 of 27", md)
        self.assertLessEqual(len(md.encode("utf-8")), gs.MAX_SUMMARY_BYTES)

    def test_render_subcommand_cli_offline(self) -> None:
        report = _sample_report(exit=0, accepted=2)
        with tempfile.TemporaryDirectory() as tmp:
            in_file = Path(tmp) / "report.json"
            sum_file = Path(tmp) / "summary.md"
            in_file.write_text(json.dumps(report), encoding="utf-8")
            stdout_buf = io.StringIO()
            with redirect_stdout(stdout_buf):
                rc = gs.main(
                    [
                        "render",
                        "--input",
                        str(in_file),
                        "--summary-out",
                        str(sum_file),
                        "--profile",
                        "strict",
                    ]
                )
            self.assertEqual(rc, 0)
            written = sum_file.read_text(encoding="utf-8")
            self.assertIn("## grasp check: Passed (`exit 0`)", written)
            self.assertIn("2 accepted", written)


class EndToEndOfflineTests(unittest.TestCase):
    def _create_mini_repo(self, root: Path, *, with_violation: bool, with_baseline: bool = False) -> None:
        rules_dir = root / ".grasp"
        rules_dir.mkdir(parents=True, exist_ok=True)
        (rules_dir / "rules.lp").write_text(
            "\n".join(
                [
                    'rule("no-eval", error).',
                    'title("no-eval", "Never call eval()").',
                    'why("no-eval", "Dynamic eval executes arbitrary input.").',
                    'fix("no-eval", "Parse data with json.loads or ast.literal_eval.").',
                    'applies("no-eval", "*.py").',
                    'scope("no-eval", M) :- module(M, _, python).',
                    'violation("no-eval", O, At) :- call(At, O, _, "eval"), def(O, _, M, _), module(M, _, python).',
                    "",
                    'rule("no-deleted-fn", error).',
                    'title("no-deleted-fn", "Keep functions").',
                    'why("no-deleted-fn", "Differential check test.").',
                    'fix("no-deleted-fn", "Restore the function.").',
                    'applies("no-deleted-fn", "*.py").',
                    'scope("no-deleted-fn", F) :- was(def(F, function, _, _)).',
                    'violation("no-deleted-fn", F, At) :- was(def(F, function, _, At)), not def(F, function, _, _).',
                    "",
                ]
            ),
            encoding="utf-8",
        )
        if with_baseline:
            (rules_dir / "baseline.lp").write_text(
                'baseline("no-eval","app.old_fn","return eval(x)",1).\n',
                encoding="utf-8",
            )
        src_body = "def run(x):\n    return eval(x)\n" if with_violation else "def run(x):\n    return int(x)\n"
        (root / "app.py").write_text(src_body, encoding="utf-8")

    def _grasp_bin(self) -> Path | None:
        candidate = REPO_ROOT / "target" / "release" / "grasp"
        return candidate if candidate.is_file() else None

    def test_real_grasp_violation_text_json_and_sarif_file(self) -> None:
        grasp_bin = self._grasp_bin()
        if grasp_bin is None:
            self.skipTest("target/release/grasp not present")

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            repo.mkdir()
            self._create_mini_repo(repo, with_violation=True, with_baseline=True)

            # 1. Text mode (default): exit 1, rich summary appended, inline annotation emitted.
            summary_file = Path(tmp) / "step_summary.md"
            summary_file.write_text("# Earlier step\n\n", encoding="utf-8")
            base_env = {
                "PATH": os.environ.get("PATH", ""),
                "GRASP_BIN": str(grasp_bin),
                "INPUT_RULES": str(repo / ".grasp"),
                "INPUT_PROFILE": "balanced",
                "INPUT_FORMAT": "text",
                "INPUT_ROOT": str(repo),
                "INPUT_CACHE": "false",
                "INPUT_SUMMARY": "true",
                "INPUT_ANNOTATIONS": "true",
                "INPUT_MAX_ANNOTATIONS": "10",
                "GITHUB_STEP_SUMMARY": str(summary_file),
                "GITHUB_WORKSPACE": str(repo),
            }
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code = gs.run_action_from_env(base_env)
            self.assertEqual(code, 1)
            stdout = out_buf.getvalue()
            self.assertIn("error[no-eval]: Never call eval()", stdout)
            self.assertIn("::error file=app.py,line=2,title=grasp [no-eval]::", stdout)

            summary = summary_file.read_text(encoding="utf-8")
            self.assertTrue(summary.startswith("# Earlier step\n\n"))
            self.assertIn("## grasp check: Failed (`exit 1`)", summary)
            self.assertIn("`app.py:2`", summary)
            self.assertIn("Parse data with json.loads or ast.literal\\_eval.", summary)
            self.assertIn("1 fixed", summary)
            self.assertIn("Skipped differential rules (1)", summary)
            self.assertIn("`no-deleted-fn`", summary)

            # Compiler diagnostics remain navigable alongside GitHub annotations.
            compiler = io.StringIO()
            with redirect_stdout(compiler):
                code = gs.run_action_from_env(dict(base_env, INPUT_FORMAT="gcc"))
            self.assertEqual(code, 1)
            self.assertIn("app.py:2: error: [no-eval]", compiler.getvalue())
            self.assertIn("::error file=app.py,line=2,", compiler.getvalue())

            # 2. JSON mode preserves exact grasp JSON payload on stdout + exit 1 + summary.
            summary_json = Path(tmp) / "summary_json.md"
            json_env = dict(
                base_env,
                INPUT_FORMAT="json",
                INPUT_ANNOTATIONS="false",
                GITHUB_STEP_SUMMARY=str(summary_json),
            )
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code_json = gs.run_action_from_env(json_env)
            self.assertEqual(code_json, 1)
            parsed = json.loads(out_buf.getvalue())
            self.assertEqual(parsed["exit"], 1)
            self.assertEqual(len(parsed["new"]), 1)
            self.assertEqual(parsed["new"][0]["rule"], "no-eval")
            self.assertIn("## grasp check: Failed (`exit 1`)", summary_json.read_text(encoding="utf-8"))

            # 3. SARIF file mode writes valid SARIF 2.1.0 + rich summary + annotations + exit 1.
            sarif_path = Path(tmp) / "out" / "grasp.sarif"
            summary_sarif = Path(tmp) / "summary_sarif.md"
            sarif_env = dict(
                base_env,
                INPUT_SARIF_FILE=str(sarif_path),
                GITHUB_STEP_SUMMARY=str(summary_sarif),
            )
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code_sarif = gs.run_action_from_env(sarif_env)
            self.assertEqual(code_sarif, 1)
            sarif_doc = json.loads(sarif_path.read_text(encoding="utf-8"))
            self.assertEqual(sarif_doc["version"], "2.1.0")
            self.assertEqual(sarif_doc["runs"][0]["results"][0]["ruleId"], "no-eval")
            self.assertIn("::error file=app.py,line=2,title=grasp [no-eval]::", out_buf.getvalue())
            sarif_md = summary_sarif.read_text(encoding="utf-8")
            self.assertIn("1 fixed", sarif_md)
            self.assertIn("Skipped differential rules (1)", sarif_md)

            # 4. SARIF stdout mode (without sarif-file) emits valid SARIF 2.1.0 + summary + exit 1.
            summary_sarif_stdout = Path(tmp) / "summary_sarif_stdout.md"
            sarif_stdout_env = dict(
                base_env,
                INPUT_FORMAT="sarif",
                INPUT_ANNOTATIONS="false",
                GITHUB_STEP_SUMMARY=str(summary_sarif_stdout),
            )
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code_sarif_stdout = gs.run_action_from_env(sarif_stdout_env)
            self.assertEqual(code_sarif_stdout, 1)
            sarif_stdout_doc = json.loads(out_buf.getvalue())
            self.assertEqual(sarif_stdout_doc["version"], "2.1.0")
            self.assertEqual(sarif_stdout_doc["runs"][0]["results"][0]["ruleId"], "no-eval")
            self.assertIn("## grasp check: Failed (`exit 1`)", summary_sarif_stdout.read_text(encoding="utf-8"))

            # 5. Summary and annotations disabled in text mode -> native grasp text, no summary file written.
            summary_disabled = Path(tmp) / "disabled.md"
            disabled_env = dict(
                base_env,
                INPUT_SUMMARY="false",
                INPUT_ANNOTATIONS="false",
                GITHUB_STEP_SUMMARY=str(summary_disabled),
            )
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code_disabled = gs.run_action_from_env(disabled_env)
            self.assertEqual(code_disabled, 1)
            self.assertFalse(summary_disabled.exists())
            self.assertNotIn("::error", out_buf.getvalue())
            self.assertIn("no-eval", out_buf.getvalue())

    def test_real_grasp_with_git_base_runs_differential_rule(self) -> None:
        grasp_bin = self._grasp_bin()
        if grasp_bin is None:
            self.skipTest("target/release/grasp not present")

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            repo.mkdir()
            self._create_mini_repo(repo, with_violation=False)
            git_env = dict(
                os.environ,
                GIT_AUTHOR_NAME="Test",
                GIT_AUTHOR_EMAIL="test@example.com",
                GIT_COMMITTER_NAME="Test",
                GIT_COMMITTER_EMAIL="test@example.com",
            )
            subprocess.run(["git", "init", "-q"], cwd=repo, env=git_env, check=True)
            subprocess.run(["git", "add", "."], cwd=repo, env=git_env, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=repo, env=git_env, check=True)
            base_sha = subprocess.check_output(
                ["git", "rev-parse", "HEAD"], cwd=repo, text=True
            ).strip()
            # Delete the function `run` in working tree so the differential rule triggers.
            (repo / "app.py").write_text("X = 1\n", encoding="utf-8")

            summary_file = Path(tmp) / "diff_summary.md"
            env = {
                "PATH": os.environ.get("PATH", ""),
                "GRASP_BIN": str(grasp_bin),
                "INPUT_RULES": str(repo / ".grasp"),
                "INPUT_BASE": base_sha,
                "INPUT_PROFILE": "balanced",
                "INPUT_FORMAT": "text",
                "INPUT_ROOT": str(repo),
                "GITHUB_STEP_SUMMARY": str(summary_file),
                "GITHUB_WORKSPACE": str(repo),
            }
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code = gs.run_action_from_env(env)
            self.assertEqual(code, 1)
            md = summary_file.read_text(encoding="utf-8")
            self.assertIn("no-deleted-fn", md)
            self.assertNotIn("Skipped differential rules", md)
            self.assertIn(f"base `{base_sha}`", md)
            self.assertIn("::error file=app.py,line=1,title=grasp [no-deleted-fn]::", out_buf.getvalue())

    def test_report_from_sarif_fallback(self) -> None:
        sarif = json.dumps(
            {
                "version": "2.1.0",
                "runs": [
                    {
                        "tool": {
                            "driver": {
                                "name": "grasp",
                                "rules": [
                                    {
                                        "id": "no-eval",
                                        "shortDescription": {"text": "No eval"},
                                        "fullDescription": {"text": "Unsafe"},
                                        "help": {"text": "Avoid eval"},
                                        "defaultConfiguration": {"level": "error"},
                                    }
                                ],
                            }
                        },
                        "results": [
                            {
                                "ruleId": "no-eval",
                                "level": "error",
                                "message": {"text": "No eval (app.f)\nFix: Avoid eval"},
                                "locations": [
                                    {
                                        "physicalLocation": {
                                            "artifactLocation": {"uri": "src/a.py"},
                                            "region": {"startLine": 7, "snippet": {"text": "eval(x)"}},
                                        }
                                    }
                                ],
                            },
                            {
                                "ruleId": "no-eval",
                                "level": "note",
                                "message": {"text": "Could not decide rule `no-eval` for app.g"},
                                "locations": [
                                    {
                                        "physicalLocation": {
                                            "artifactLocation": {"uri": "src/b.py"},
                                            "region": {"startLine": 3, "snippet": {"text": "fn(x)"}},
                                        }
                                    }
                                ],
                            },
                        ],
                    }
                ],
            }
        )
        rep = gs.report_from_sarif(sarif, 1)
        self.assertIsNotNone(rep)
        assert rep is not None
        self.assertEqual(len(rep["new"]), 1)
        self.assertEqual(rep["new"][0]["path"], "src/a.py")
        self.assertEqual(rep["new"][0]["line"], 7)
        self.assertEqual(len(rep["unknown"]), 1)
        self.assertEqual(rep["unknown"][0]["path"], "src/b.py")

    def test_real_grasp_pass_and_invalid_format_exit_codes(self) -> None:
        grasp_bin = self._grasp_bin()
        if grasp_bin is None:
            self.skipTest("target/release/grasp not present")

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            repo.mkdir()
            self._create_mini_repo(repo, with_violation=False)
            summary_pass = Path(tmp) / "pass.md"
            env = {
                "PATH": os.environ.get("PATH", ""),
                "GRASP_BIN": str(grasp_bin),
                "INPUT_RULES": str(repo / ".grasp"),
                "INPUT_PROFILE": "balanced",
                "INPUT_FORMAT": "text",
                "INPUT_ROOT": str(repo),
                "INPUT_CACHE": "false",
                "GITHUB_STEP_SUMMARY": str(summary_pass),
                "GITHUB_WORKSPACE": str(repo),
            }
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code = gs.run_action_from_env(env)
            self.assertEqual(code, 0)
            self.assertNotIn("::error", out_buf.getvalue())
            self.assertIn("## grasp check: Passed (`exit 0`)", summary_pass.read_text(encoding="utf-8"))

            # Unknown format delegates to grasp and preserves exit 2 + writes error summary.
            summary_bad = Path(tmp) / "bad.md"
            bad_env = dict(env, INPUT_FORMAT="xml", GITHUB_STEP_SUMMARY=str(summary_bad))
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code_bad = gs.run_action_from_env(bad_env)
            self.assertEqual(code_bad, 2)
            self.assertRegex(err_buf.getvalue(), r"--format takes .*not `xml`")
            self.assertIn("## grasp check: Failed (`exit 2`)", summary_bad.read_text(encoding="utf-8"))

    def test_real_grasp_undecided_missing_external_exit_3(self) -> None:
        grasp_bin = self._grasp_bin()
        if grasp_bin is None:
            self.skipTest("target/release/grasp not present")

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            rules_dir = repo / ".grasp"
            rules_dir.mkdir(parents=True)
            (rules_dir / "ext.lp").write_text(
                "\n".join(
                    [
                        'external("vuln", 3).',
                        'rule("no-vuln", error).',
                        'title("no-vuln", "Do not import vulnerable packages").',
                        'why("no-vuln", "Known advisory.").',
                        'fix("no-vuln", "Upgrade dependency.").',
                        'applies("no-vuln", "*.py").',
                        'scope("no-vuln", M) :- module(M, _, python).',
                        'violation("no-vuln", P, At) :- vuln(P, _, _), imports(M, P, At, _), module(M, _, python).',
                        "",
                    ]
                ),
                encoding="utf-8",
            )
            (repo / "app.py").write_text("import os\n", encoding="utf-8")
            summary_file = Path(tmp) / "undecided.md"
            env = {
                "PATH": os.environ.get("PATH", ""),
                "GRASP_BIN": str(grasp_bin),
                "INPUT_RULES": str(rules_dir),
                "INPUT_PROFILE": "balanced",
                "INPUT_FORMAT": "text",
                "INPUT_ROOT": str(repo),
                "GITHUB_STEP_SUMMARY": str(summary_file),
                "GITHUB_WORKSPACE": str(repo),
            }
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code = gs.run_action_from_env(env)
            self.assertEqual(code, 3)
            self.assertIn("::warning title=grasp undecided [missing-external]::", out_buf.getvalue())
            md = summary_file.read_text(encoding="utf-8")
            self.assertIn("## grasp check: Undecided (`exit 3`)", md)
            self.assertIn("Missing external facts (1)", md)
            self.assertIn("`vuln`", md)

    def test_stub_grasp_cache_env_and_non_json_failure(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            stub = tmp_path / "fake-grasp"
            stub.write_text(
                "#!/usr/bin/env python3\n"
                "import os, sys\n"
                "sys.stderr.write('error: bad .lp rule\\nGRASP_CACHE_DIR=' + os.environ.get('GRASP_CACHE_DIR', '') + '\\n')\n"
                "sys.exit(2)\n",
                encoding="utf-8",
            )
            stub.chmod(stub.stat().st_mode | stat.S_IXUSR)
            summary_file = tmp_path / "fail.md"
            runner_temp = tmp_path / "runner-temp"
            runner_temp.mkdir()
            env = {
                "PATH": os.environ.get("PATH", ""),
                "GRASP_BIN": str(stub),
                "INPUT_CACHE": "true",
                "RUNNER_TEMP": str(runner_temp),
                "GITHUB_STEP_SUMMARY": str(summary_file),
            }
            out_buf, err_buf = io.StringIO(), io.StringIO()
            with redirect_stdout(out_buf), redirect_stderr(err_buf):
                code = gs.run_action_from_env(env)
            self.assertEqual(code, 2)
            self.assertIn(str(runner_temp / "grasp-cache"), err_buf.getvalue())
            self.assertIn("::error title=grasp check (exit 2)::error: bad .lp rule", out_buf.getvalue())
            md = summary_file.read_text(encoding="utf-8")
            self.assertIn("## grasp check: Failed (`exit 2`)", md)
            self.assertIn("error: bad .lp rule", md)

    def test_subprocess_invocation_preserves_exit_code_and_summary(self) -> None:
        grasp_bin = self._grasp_bin()
        if grasp_bin is None:
            self.skipTest("target/release/grasp not present")

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "repo"
            repo.mkdir()
            self._create_mini_repo(repo, with_violation=True)
            summary_file = Path(tmp) / "sub.md"
            env = dict(
                os.environ,
                GRASP_BIN=str(grasp_bin),
                INPUT_RULES=str(repo / ".grasp"),
                INPUT_ROOT=str(repo),
                GITHUB_STEP_SUMMARY=str(summary_file),
                GITHUB_WORKSPACE=str(repo),
            )
            proc = subprocess.run(
                [sys.executable, str(SCRIPTS_DIR / "github_summary.py"), "run"],
                env=env,
                capture_output=True,
                text=True,
                check=False,
            )
            self.assertEqual(proc.returncode, 1)
            self.assertIn("## grasp check: Failed (`exit 1`)", summary_file.read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
