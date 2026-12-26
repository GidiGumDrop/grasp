#!/usr/bin/env python3
"""Render rich GitHub Actions PR check summaries and safe inline annotations for grasp.

Used by action.yml (via `python3 "$ACTION_PATH/scripts/github_summary.py" run`) and
callable offline via `render` for testing or custom CI steps. Uses only the Python
standard library.
"""

from __future__ import annotations

import argparse
import json
import os
import posixpath
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import unquote

# GitHub enforces a 1 MiB limit on GITHUB_STEP_SUMMARY and 10 annotations per severity
# level per step (50 total per job). Keep well within those limits.
MAX_SUMMARY_BYTES = 512 * 1024
DEFAULT_MAX_ANNOTATIONS = 20
MAX_ANNOTATIONS_PER_LEVEL = 10
MAX_FINDINGS_PER_RULE = 20
MAX_SUMMARY_FINDINGS = 60
MAX_UNDECIDED_SUMMARY = 30
MAX_DIAGNOSTIC_ITEMS = 30
MAX_SNIPPET_CHARS = 160
MAX_TEXT_CHARS = 500
MAX_ANNOTATION_MSG_CHARS = 400
MAX_ANNOTATION_TITLE_CHARS = 120
MAX_STDERR_CHARS = 4000
MAX_TERM_DEPTH = 16

_ANSI_RE = re.compile(
    r"\x1b(?:\][^\x07\x1b]*(?:\x07|\x1b\\)|\[[0-?]*[ -/]*[@-~]|[@-Z\\-_])"
)
_BIDI_CHARS = frozenset(
    {
        "\u061c",
        "\u200e",
        "\u200f",
        "\u202a",
        "\u202b",
        "\u202c",
        "\u202d",
        "\u202e",
        "\u2066",
        "\u2067",
        "\u2068",
        "\u2069",
    }
)
_WINDOWS_DRIVE_RE = re.compile(r"^[A-Za-z]:")
_MD_ESCAPE_CHARS = frozenset(r"\`*_{}[]()#+!|~")


@dataclass(frozen=True)
class RunContext:
    """Non-secret configuration displayed for context in summaries."""

    profile: str = "balanced"
    base: str = ""
    root: str = "."
    rules: str = ".grasp"
    facts: str = ""
    sarif_file: str = ""
    workspace: str = ""


@dataclass(frozen=True)
class AnnotationResult:
    """Rendered workflow command lines and capping metadata."""

    lines: list[str]
    total_candidates: int
    omitted: int


def strip_unsafe_chars(text: Any, *, keep_newlines: bool = False) -> str:
    """Remove ANSI escapes, Unicode bidi controls, and C0/C1 control characters."""
    raw = "" if text is None else str(text)
    cleaned = _ANSI_RE.sub("", raw)
    out: list[str] = []
    for ch in cleaned:
        if ch in _BIDI_CHARS:
            continue
        code = ord(ch)
        if ch == "\n":
            out.append("\n" if keep_newlines else " ")
        elif ch == "\r":
            if not keep_newlines:
                out.append(" ")
        elif ch == "\t":
            out.append(" ")
        elif code < 0x20 or 0x7F <= code <= 0x9F:
            continue
        else:
            out.append(ch)
    return "".join(out)


def single_line(text: Any, max_len: int = MAX_TEXT_CHARS) -> str:
    """Sanitize untrusted text into a bounded single-line string."""
    s = strip_unsafe_chars(text, keep_newlines=False)
    s = re.sub(r"\s+", " ", s).strip()
    if max_len > 0 and len(s) > max_len:
        if max_len <= 3:
            return s[:max_len]
        return s[: max_len - 3].rstrip() + "..."
    return s


def md_escape(text: Any, max_len: int = MAX_TEXT_CHARS) -> str:
    """Escape untrusted text for safe inline Markdown and GFM table cells."""
    s = single_line(text, max_len=max_len)
    s = s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
    out: list[str] = []
    for ch in s:
        if ch in _MD_ESCAPE_CHARS:
            out.append("\\" + ch)
        else:
            out.append(ch)
    return "".join(out)


def md_code(text: Any, *, max_len: int = MAX_SNIPPET_CHARS, in_table: bool = False) -> str:
    """Wrap untrusted text in a CommonMark-safe inline code span."""
    s = single_line(text, max_len=max_len)
    if not s:
        return "`(empty)`"
    if in_table:
        # In GFM tables, unescaped `|` splits cells even inside backticks.
        s = s.replace("|", "\\|")
    longest = 0
    run = 0
    for ch in s:
        if ch == "`":
            run += 1
            if run > longest:
                longest = run
        else:
            run = 0
    fence = "`" * (longest + 1)
    if s.startswith("`") or s.endswith("`") or (s.startswith(" ") and s.endswith(" ")):
        return f"{fence} {s} {fence}"
    return f"{fence}{s}{fence}"


def md_code_block(text: Any, *, max_len: int = MAX_STDERR_CHARS) -> str:
    """Wrap untrusted multi-line text in a safe Markdown fenced code block."""
    s = strip_unsafe_chars(text, keep_newlines=True).strip("\n")
    if len(s) > max_len:
        s = s[:max_len].rstrip() + "\n... (truncated)"
    longest_tilde = 2
    for match in re.finditer(r"~+", s):
        if len(match.group(0)) > longest_tilde:
            longest_tilde = len(match.group(0))
    fence = "~" * (longest_tilde + 1)
    return f"{fence}text\n{s}\n{fence}"


def escape_property(value: Any, max_len: int = MAX_ANNOTATION_TITLE_CHARS) -> str:
    """Escape a GitHub Actions workflow command property value (file, title)."""
    s = single_line(value, max_len=max_len)
    return (
        s.replace("%", "%25")
        .replace("\r", "%0D")
        .replace("\n", "%0A")
        .replace(":", "%3A")
        .replace(",", "%2C")
    )


def escape_data(value: Any, max_len: int = MAX_ANNOTATION_MSG_CHARS) -> str:
    """Escape a GitHub Actions workflow command message body."""
    s = single_line(value, max_len=max_len)
    return s.replace("%", "%25").replace("\r", "%0D").replace("\n", "%0A")


def safe_log_line(line: str) -> str:
    """Prevent untrusted log lines from being parsed as GitHub workflow commands."""
    s = strip_unsafe_chars(line, keep_newlines=False)
    if s.lstrip().startswith("::"):
        return "  | " + s.lstrip()
    return s


def _normalize_rel_dir(root: str, workspace: str = "") -> str | None:
    """Return a clean repo-relative POSIX prefix for `root`, or None if unsafe."""
    raw = (root or ".").strip()
    if raw in ("", ".", "./"):
        return ""
    if any(ch in raw for ch in ("\n", "\r", "\x00")):
        return None
    if workspace and os.path.isabs(raw):
        try:
            rel = os.path.relpath(os.path.realpath(raw), os.path.realpath(workspace))
        except ValueError:
            return None
        raw = rel
    posix = raw.replace("\\", "/")
    if posix.startswith("/") or _WINDOWS_DRIVE_RE.match(posix):
        return None
    norm = posixpath.normpath(posix)
    if norm in ("", "."):
        return ""
    if norm == ".." or norm.startswith("../"):
        return None
    return norm


def resolve_repo_path(path: Any, root: str = ".", workspace: str = "") -> str | None:
    """Validate and normalize a finding path to a safe repo-relative POSIX path.

    Returns None when the path is empty, absolute, contains control characters, or
    traverses outside the repository root.
    """
    if not isinstance(path, str):
        return None
    if not path or any(ord(ch) < 0x20 or ch in _BIDI_CHARS for ch in path):
        return None
    posix = path.replace("\\", "/").strip()
    if not posix or posix.startswith("/") or _WINDOWS_DRIVE_RE.match(posix):
        return None
    norm = posixpath.normpath(posix)
    if norm in ("", ".", "..") or norm.startswith("../"):
        return None
    prefix = _normalize_rel_dir(root, workspace=workspace)
    if prefix is None:
        return None
    if not prefix:
        return norm
    combined = posixpath.normpath(f"{prefix}/{norm}")
    if combined in ("", ".", "..") or combined.startswith("../"):
        return None
    return combined


def display_location(path: Any, line: Any, root: str = ".", workspace: str = "") -> str:
    """Format a finding location for human display (always sanitized)."""
    safe_path = resolve_repo_path(path, root=root, workspace=workspace)
    shown_path = safe_path if safe_path is not None else single_line(path, max_len=160)
    if not shown_path:
        shown_path = "(unknown location)"
    line_num = _positive_int(line)
    if line_num is not None:
        return f"{shown_path}:{line_num}"
    return shown_path


def finding_location(item: dict[str, Any], ctx: RunContext) -> str:
    """Where a finding is. What a change took out is in the base revision only."""
    shown = display_location(item.get("path"), item.get("line"), ctx.root, ctx.workspace)
    return f"{shown} (before this change)" if item.get("old") is True else shown


def _positive_int(value: Any) -> int | None:
    if isinstance(value, bool):
        return None
    if isinstance(value, int) and value > 0:
        return value
    if isinstance(value, str) and value.isdigit():
        num = int(value)
        return num if num > 0 else None
    return None


def _nonneg_int(value: Any, default: int = 0) -> int:
    if isinstance(value, bool):
        return default
    if isinstance(value, int) and value >= 0:
        return value
    return default


def _parse_term(text: str, pos: int, depth: int) -> tuple[str | None, int]:
    """Parse one grasp tuple-encoded subject term, matching crates/core/src/text.rs."""
    if depth > MAX_TERM_DEPTH or pos >= len(text):
        return None, pos
    ch = text[pos]
    if ch in ("'", '"'):
        quote = ch
        i = pos + 1
        out: list[str] = []
        while i < len(text):
            c = text[i]
            if c == "\\":
                if i + 1 >= len(text):
                    return None, pos
                out.append(text[i + 1])
                i += 2
            elif c == quote:
                return "".join(out), i + 1
            else:
                out.append(c)
                i += 1
        return None, pos
    if ch != "(":
        end = pos
        while end < len(text) and text[end] not in (",", ")"):
            end += 1
        if end == pos or end >= len(text):
            return None, pos
        return text[pos:end], end
    i = pos + 1
    parts: list[str] = []
    while i < len(text) and text[i] != ")":
        part, next_i = _parse_term(text, i, depth + 1)
        if part is None:
            return None, pos
        parts.append(part)
        i = next_i
        while i < len(text) and text[i] == ",":
            i += 1
        while i < len(text) and text[i].isspace():
            i += 1
    if i >= len(text) or text[i] != ")" or not parts:
        return None, pos
    head, args = parts[0], parts[1:]
    if head == "":
        return ", ".join(args), i + 1
    if head == "at" and len(args) >= 2:
        return f"{args[0]}:{args[1]}", i + 1
    return f"{head}({', '.join(args)})", i + 1


def readable_subject(subject: Any) -> str:
    """Format grasp's tuple-encoded subjects cleanly for humans."""
    # Cut it short only once it is read: half a tuple cannot be.
    raw = single_line(subject, max_len=0)
    if raw.startswith("("):
        parsed, end = _parse_term(raw, 0, 0)
        if parsed is not None and end == len(raw):
            raw = parsed
    return single_line(raw, max_len=MAX_SNIPPET_CHARS)


def _severity_rank(severity: str) -> int:
    sev = severity.lower()
    if sev == "error":
        return 0
    if sev in ("warn", "warning"):
        return 1
    return 2


def _severity_label(severity: str) -> str:
    sev = single_line(severity, max_len=32).lower()
    if sev == "error":
        return "error"
    if sev in ("warn", "warning"):
        return "warning"
    return sev or "note"


def _plural(count: int, singular: str, plural: str | None = None) -> str:
    word = singular if count == 1 else (plural or f"{singular}s")
    return f"{count:,} {word}"


def _as_finding_list(value: Any) -> list[dict[str, Any]]:
    if not isinstance(value, list):
        return []
    return [item for item in value if isinstance(item, dict)]


def _as_str_list(value: Any) -> list[str]:
    if not isinstance(value, list):
        return []
    return [str(item) for item in value if item is not None]


def _extract_timings(report: dict[str, Any]) -> tuple[float, list[tuple[str, float]], int, int]:
    raw = report.get("timings")
    if not isinstance(raw, dict):
        return 0.0, [], 0, 0
    phases: list[tuple[str, float]] = []
    for key in ("parse", "facts", "rules", "read"):
        val = raw.get(key)
        if isinstance(val, (int, float)) and not isinstance(val, bool) and val >= 0:
            phases.append((key, float(val)))
    total = sum(v for _, v in phases)
    n_facts = _nonneg_int(raw.get("n_facts"), 0)
    n_parsed = _nonneg_int(raw.get("n_parsed"), 0)
    return total, phases, n_parsed, n_facts


def verdict_info(
    exit_code: int,
    new_findings: list[dict[str, Any]],
    unknowns: list[dict[str, Any]],
    *,
    vacuous: list[str],
    parse_errors: list[str],
    missing_externals: list[str],
) -> tuple[str, str]:
    """Return (short_status, detail_sentence) for a grasp check exit code."""
    n_errors = sum(1 for f in new_findings if _severity_label(f.get("severity", "")) == "error")
    n_warnings = len(new_findings) - n_errors
    parts: list[str] = []
    if n_errors and n_warnings:
        parts.append(
            f"{_plural(len(new_findings), 'new finding')} "
            f"({_plural(n_errors, 'error')}, {_plural(n_warnings, 'warning')})"
        )
    elif n_errors:
        parts.append(_plural(n_errors, "new error"))
    elif n_warnings:
        parts.append(_plural(n_warnings, "new warning"))

    if vacuous:
        parts.append(_plural(len(vacuous), "vacuous rule"))
    if parse_errors:
        parts.append(_plural(len(parse_errors), "parse error"))
    if missing_externals:
        parts.append(_plural(len(missing_externals), "missing external fact"))
    if unknowns:
        parts.append(_plural(len(unknowns), "undecided place"))

    if exit_code == 0:
        status = "Passed (with warnings)" if n_warnings else "Passed"
        detail = ", ".join(parts) if parts else "no new findings"
    elif exit_code == 1:
        status = "Failed"
        detail = ", ".join(parts) if parts else "rule violation"
    elif exit_code == 2:
        status = "Error"
        detail = ", ".join(parts) if parts else "invalid rules, options, or parse error"
    elif exit_code == 3:
        status = "Undecided"
        detail = ", ".join(parts) if parts else "could not decide all rules"
    else:
        status = "Failed"
        detail = ", ".join(parts) if parts else f"grasp exited with status {exit_code}"
    return status, detail


def _group_findings(findings: list[dict[str, Any]]) -> list[tuple[str, list[dict[str, Any]]]]:
    """Group findings by rule ID, ordered by severity (error first) then rule ID."""
    grouped: dict[str, list[dict[str, Any]]] = {}
    for item in findings:
        rule = str(item.get("rule", "(unknown)"))
        grouped.setdefault(rule, []).append(item)
    groups = list(grouped.items())
    groups.sort(
        key=lambda pair: (
            _severity_rank(_severity_label(pair[1][0].get("severity", ""))),
            pair[0],
        )
    )
    return groups


def render_annotations(
    report: dict[str, Any],
    exit_code: int,
    ctx: RunContext,
    *,
    max_annotations: int = DEFAULT_MAX_ANNOTATIONS,
) -> AnnotationResult:
    """Build safe GitHub Actions workflow command lines (`::error`, `::warning`, `::notice`).

    Respects both `max_annotations` and GitHub's 10-per-level step cap, prioritizing
    errors and blocking diagnostics before warnings and non-blocking notices.
    """
    cap = max(0, max_annotations)
    candidates: list[tuple[int, str, str | None, int | None, str, str]] = []
    # Tuple: (priority, level, safe_file, line, title, message)

    new_findings = _as_finding_list(report.get("new"))
    for item in sorted(
        new_findings,
        key=lambda f: (
            _severity_rank(_severity_label(f.get("severity", ""))),
            str(f.get("rule", "")),
            str(f.get("path", "")),
            _positive_int(f.get("line")) or 0,
        ),
    ):
        sev = _severity_label(item.get("severity", ""))
        if sev == "error":
            level, prio = "error", 0
        elif sev == "warning":
            level, prio = "warning", 3
        else:
            level, prio = "notice", 5
        rule = single_line(item.get("rule", "grasp"), max_len=80)
        title_text = single_line(item.get("title", ""), max_len=160)
        fix_text = single_line(item.get("fix", ""), max_len=200)
        subject_text = readable_subject(item.get("subject", ""))
        safe_file = resolve_repo_path(item.get("path"), root=ctx.root, workspace=ctx.workspace)
        if item.get("old") is True:
            safe_file = None  # the files of the pull request have something else there
        line = _positive_int(item.get("line")) if safe_file is not None else None
        msg_parts: list[str] = []
        if title_text:
            msg_parts.append(title_text)
        elif subject_text:
            msg_parts.append(subject_text)
        if safe_file is None and item.get("path"):
            msg_parts.append(f"at {finding_location(item, ctx)}")
        if fix_text:
            msg_parts.append(f"Fix: {fix_text}")
        message = " — ".join(msg_parts) or f"Rule {rule} failed"
        candidates.append((prio, level, safe_file, line, f"grasp [{rule}]", message))

    for err in _as_str_list(report.get("parse_errors")):
        raw_path, _, rest = err.partition(":")
        safe_file = resolve_repo_path(raw_path.strip(), root=ctx.root, workspace=ctx.workspace)
        msg = f"Cannot parse {single_line(err, max_len=280)}"
        found = re.search(r"\bline (\d+)", rest)
        line = _positive_int(found.group(1)) if found and safe_file is not None else None
        candidates.append((1, "error", safe_file, line, "grasp [parse-error]", msg))

    for rule in _as_str_list(report.get("vacuous")):
        clean_rule = single_line(rule, max_len=80)
        msg = f"Rule `{clean_rule}` matched nothing in this codebase (exit 2)."
        candidates.append((1, "error", None, None, f"grasp vacuous [{clean_rule}]", msg))

    for pred in _as_str_list(report.get("missing_externals")):
        clean_pred = single_line(pred, max_len=80)
        msg = f"No current external facts for `{clean_pred}`; pass them via the `facts` input."
        candidates.append((2, "warning", None, None, "grasp undecided [missing-external]", msg))

    unknowns = _as_finding_list(report.get("unknown"))
    unk_level = "warning" if exit_code == 3 else "notice"
    unk_prio = 2 if exit_code == 3 else 4
    for item in unknowns:
        rule = single_line(item.get("rule", "grasp"), max_len=80)
        safe_file = resolve_repo_path(item.get("path"), root=ctx.root, workspace=ctx.workspace)
        line = _positive_int(item.get("line")) if safe_file is not None else None
        subj = readable_subject(item.get("subject", ""))
        title_text = single_line(item.get("title", ""), max_len=140)
        msg = f"Could not decide `{rule}`"
        if title_text:
            msg += f" ({title_text})"
        if subj:
            msg += f" for {subj}"
        if safe_file is None and item.get("path"):
            msg += f" at {display_location(item.get('path'), item.get('line'), ctx.root, ctx.workspace)}"
        candidates.append((unk_prio, unk_level, safe_file, line, f"grasp undecided [{rule}]", msg))

    candidates.sort(key=lambda c: c[0])

    level_counts = {"error": 0, "warning": 0, "notice": 0}
    lines: list[str] = []
    for _, level, safe_file, line, title, message in candidates:
        if len(lines) >= cap:
            break
        if level_counts[level] >= MAX_ANNOTATIONS_PER_LEVEL:
            continue
        props: list[str] = []
        if safe_file is not None:
            props.append(f"file={escape_property(safe_file, max_len=240)}")
            if line is not None:
                props.append(f"line={line}")
        props.append(f"title={escape_property(title)}")
        prop_str = ",".join(props)
        lines.append(f"::{level} {prop_str}::{escape_data(message)}")
        level_counts[level] += 1

    omitted = max(0, len(candidates) - len(lines))
    return AnnotationResult(lines=lines, total_candidates=len(candidates), omitted=omitted)


def render_failure_annotations(
    exit_code: int,
    stderr_text: str,
    *,
    max_annotations: int = DEFAULT_MAX_ANNOTATIONS,
) -> AnnotationResult:
    """Emit a single safe error annotation when grasp fails before producing JSON."""
    if max_annotations <= 0:
        return AnnotationResult(lines=[], total_candidates=1, omitted=1)
    first_line = ""
    for raw in strip_unsafe_chars(stderr_text, keep_newlines=True).splitlines():
        trimmed = raw.strip()
        if trimmed:
            first_line = trimmed
            break
    msg = first_line or f"grasp check exited with status {exit_code}"
    line = f"::error title={escape_property(f'grasp check (exit {exit_code})')}::{escape_data(msg)}"
    return AnnotationResult(lines=[line], total_candidates=1, omitted=0)


def render_markdown_summary(
    report: dict[str, Any],
    exit_code: int,
    ctx: RunContext,
    *,
    annotations_result: AnnotationResult | None = None,
    max_findings_per_rule: int = MAX_FINDINGS_PER_RULE,
    max_total_findings: int = MAX_SUMMARY_FINDINGS,
) -> str:
    """Render a sanitized, GitHub-Flavored Markdown summary for GITHUB_STEP_SUMMARY."""
    new_findings = _as_finding_list(report.get("new"))
    unknowns = _as_finding_list(report.get("unknown"))
    vacuous = _as_str_list(report.get("vacuous"))
    not_run = _as_str_list(report.get("not_run"))
    parse_errors = _as_str_list(report.get("parse_errors"))
    missing_externals = _as_str_list(report.get("missing_externals"))
    warnings = _as_str_list(report.get("warnings"))
    accepted = _nonneg_int(report.get("accepted"), 0)
    fixed = _nonneg_int(report.get("fixed"), 0)
    scope = report.get("scope") if isinstance(report.get("scope"), dict) else {}
    total_sec, phases, n_parsed, n_facts = _extract_timings(report)

    n_errors = sum(1 for f in new_findings if _severity_label(f.get("severity", "")) == "error")
    n_warnings = len(new_findings) - n_errors
    status, detail = verdict_info(
        exit_code,
        new_findings,
        unknowns,
        vacuous=vacuous,
        parse_errors=parse_errors,
        missing_externals=missing_externals,
    )

    rules_checked = len((set(scope) | set(vacuous)) - set(not_run))
    phase_str = ", ".join(f"{name} {dur:.2f}s" for name, dur in phases)
    timing_cell = f"{total_sec:.2f}s"
    if phase_str:
        timing_cell += f" ({phase_str})"
    if n_parsed or n_facts:
        timing_cell += f" · {_plural(n_parsed, 'file')}, {_plural(n_facts, 'fact')}"

    baseline_parts = [f"{accepted:,} accepted"]
    if fixed > 0:
        baseline_parts.append(f"{fixed:,} fixed")
    baseline_cell = ", ".join(baseline_parts)

    diag_parts: list[str] = []
    if not_run:
        diag_parts.append(f"{len(not_run)} skipped (`--base` not set)")
    if unknowns:
        diag_parts.append(_plural(len(unknowns), "undecided place"))
    if vacuous:
        diag_parts.append(_plural(len(vacuous), "vacuous rule"))
    if parse_errors:
        diag_parts.append(_plural(len(parse_errors), "parse error"))
    if missing_externals:
        diag_parts.append(_plural(len(missing_externals), "missing external"))
    if warnings:
        diag_parts.append(_plural(len(warnings), "warning"))
    diag_cell = ", ".join(diag_parts) if diag_parts else "none"

    findings_cell = f"{len(new_findings):,} (`{n_errors}` error, `{n_warnings}` warning)"

    out: list[str] = []
    out.append(f"## grasp check: {status} (`exit {exit_code}`)")
    out.append("")
    out.append(f"**Verdict:** {md_escape(detail)}")
    out.append("")
    out.append("| Metric | Value |")
    out.append("| --- | --- |")
    out.append(f"| Verdict | **{md_escape(status)}** (`exit {exit_code}`) |")
    out.append(f"| New findings | {findings_cell} |")
    out.append(f"| Baseline | {baseline_cell} |")
    out.append(f"| Rules checked | {rules_checked:,} checked, {len(not_run):,} skipped |")
    out.append(f"| Diagnostics | {diag_cell} |")
    out.append(f"| Timing | {timing_cell} |")

    run_bits = [f"profile {md_code(ctx.profile, in_table=True)}"]
    if ctx.base:
        run_bits.append(f"base {md_code(ctx.base, in_table=True)}")
    if ctx.root and ctx.root not in (".", "./"):
        run_bits.append(f"root {md_code(ctx.root, in_table=True)}")
    if ctx.sarif_file:
        run_bits.append(f"sarif {md_code(ctx.sarif_file, in_table=True)}")
    out.append(f"| Configuration | {', '.join(run_bits)} |")
    out.append("")

    if new_findings:
        out.append("### New findings")
        out.append("")
        shown_total = 0
        hidden_total = 0
        for rule, items in _group_findings(new_findings):
            first = items[0]
            sev = _severity_label(first.get("severity", ""))
            title = single_line(first.get("title", ""), max_len=200)
            why = single_line(first.get("why", ""), max_len=360)
            fix = single_line(first.get("fix", ""), max_len=360)
            heading = f"#### `{md_escape(sev)}` · {md_code(rule)}"
            if title:
                heading += f" — {md_escape(title)}"
            heading += f" ({len(items)})"
            out.append(heading)
            out.append("")
            if fix:
                out.append(f"- **Remediation:** {md_escape(fix)}")
            if why:
                out.append(f"- **Why:** {md_escape(why)}")
            if fix or why:
                out.append("")

            remaining = max(0, max_total_findings - shown_total)
            limit = min(len(items), max_findings_per_rule, remaining)
            if limit > 0:
                out.append("| Location | Code | Subject |")
                out.append("| --- | --- | --- |")
                for item in items[:limit]:
                    loc = finding_location(item, ctx)
                    snippet = single_line(item.get("snippet", ""), max_len=MAX_SNIPPET_CHARS)
                    subj = readable_subject(item.get("subject", ""))
                    code_cell = md_code(snippet, in_table=True) if snippet else md_code(subj, in_table=True)
                    subj_cell = md_code(subj, in_table=True) if subj else "—"
                    out.append(f"| {md_code(loc, in_table=True)} | {code_cell} | {subj_cell} |")
                shown_total += limit
                if len(items) > limit:
                    omitted = len(items) - limit
                    hidden_total += omitted
                    out.append("")
                    out.append(
                        f"_…and {omitted:,} more finding(s) for {md_code(rule)} "
                        "(see workflow logs or JSON/SARIF output)._"
                    )
                out.append("")
            else:
                hidden_total += len(items)
                out.append(
                    f"_Summary finding limit reached ({max_total_findings}); "
                    f"{len(items):,} finding(s) omitted for {md_code(rule)}._"
                )
                out.append("")

        if hidden_total > 0:
            out.append(
                f"_Total findings omitted from summary tables: {hidden_total:,}._"
            )
            out.append("")

    if accepted > 0 or fixed > 0:
        out.append("### Baseline")
        out.append("")
        if accepted > 0:
            out.append(f"- **Accepted known findings:** {accepted:,} (unchanged findings suppressed by baseline)")
        if fixed > 0:
            out.append(
                f"- **Fixed baseline entries:** {fixed:,} no longer triggered "
                "(run `grasp baseline` to prune them)"
            )
        out.append("")

    has_diagnostics = any((unknowns, not_run, vacuous, parse_errors, missing_externals, warnings))
    if has_diagnostics:
        out.append("### Skipped & undecided diagnostics")
        out.append("")
        if unknowns:
            blocking_note = (
                "blocking (`exit 3`)" if exit_code == 3 else "non-blocking (reported)"
            )
            out.append(f"#### Undecided places ({len(unknowns):,}, {blocking_note})")
            out.append("")
            out.append("| Rule | Location | Subject / Code |")
            out.append("| --- | --- | --- |")
            for item in unknowns[:MAX_UNDECIDED_SUMMARY]:
                rule = str(item.get("rule", "(unknown)"))
                loc = display_location(
                    item.get("path"),
                    item.get("line"),
                    root=ctx.root,
                    workspace=ctx.workspace,
                )
                snippet = single_line(item.get("snippet", ""), max_len=MAX_SNIPPET_CHARS)
                subj = readable_subject(item.get("subject", ""))
                detail_cell = md_code(snippet or subj, in_table=True)
                out.append(
                    f"| {md_code(rule, in_table=True)} | {md_code(loc, in_table=True)} | {detail_cell} |"
                )
            if len(unknowns) > MAX_UNDECIDED_SUMMARY:
                out.append("")
                out.append(
                    f"_…and {len(unknowns) - MAX_UNDECIDED_SUMMARY:,} more undecided place(s)._"
                )
            out.append("")

        if missing_externals:
            out.append(f"#### Missing external facts ({len(missing_externals):,})")
            out.append("")
            out.append(
                "Pass current JSONL facts via the `facts` action input (for example from "
                "`grasp osv` or `grasp scip`)."
            )
            out.append("")
            for pred in missing_externals[:MAX_DIAGNOSTIC_ITEMS]:
                out.append(f"- {md_code(pred)}")
            if len(missing_externals) > MAX_DIAGNOSTIC_ITEMS:
                out.append(f"- _…and {len(missing_externals) - MAX_DIAGNOSTIC_ITEMS:,} more_")
            out.append("")

        if not_run:
            out.append(f"#### Skipped differential rules ({len(not_run):,})")
            out.append("")
            out.append(
                "These change rules were skipped because no `base` revision was provided. "
                "Set `base: ${{ github.event.pull_request.base.sha }}` (with `fetch-depth: 0` "
                "in `actions/checkout`) to run them on pull requests."
            )
            out.append("")
            for rule in not_run[:MAX_DIAGNOSTIC_ITEMS]:
                out.append(f"- {md_code(rule)}")
            if len(not_run) > MAX_DIAGNOSTIC_ITEMS:
                out.append(f"- _…and {len(not_run) - MAX_DIAGNOSTIC_ITEMS:,} more_")
            out.append("")

        if vacuous:
            out.append(f"#### Vacuous rules ({len(vacuous):,})")
            out.append("")
            out.append(
                "These rules matched nothing in this codebase (`scope == 0`) and caused `exit 2`. "
                "Fix the rule scope or disable the rule in `.grasp/settings.lp`."
            )
            out.append("")
            for rule in vacuous[:MAX_DIAGNOSTIC_ITEMS]:
                out.append(f"- {md_code(rule)}")
            if len(vacuous) > MAX_DIAGNOSTIC_ITEMS:
                out.append(f"- _…and {len(vacuous) - MAX_DIAGNOSTIC_ITEMS:,} more_")
            out.append("")

        if parse_errors:
            out.append(f"#### Parse errors ({len(parse_errors):,})")
            out.append("")
            for err in parse_errors[:MAX_DIAGNOSTIC_ITEMS]:
                out.append(f"- {md_code(err, max_len=240)}")
            if len(parse_errors) > MAX_DIAGNOSTIC_ITEMS:
                out.append(f"- _…and {len(parse_errors) - MAX_DIAGNOSTIC_ITEMS:,} more_")
            out.append("")

        if warnings:
            out.append(f"#### Warnings ({len(warnings):,})")
            out.append("")
            for warn in warnings[:MAX_DIAGNOSTIC_ITEMS]:
                out.append(f"- {md_escape(warn)}")
            if len(warnings) > MAX_DIAGNOSTIC_ITEMS:
                out.append(f"- _…and {len(warnings) - MAX_DIAGNOSTIC_ITEMS:,} more_")
            out.append("")

    if scope or phases:
        out.append("<details>")
        out.append(f"<summary>Timing &amp; rule scope ({len(scope):,} rules with matches)</summary>")
        out.append("")
        if phases:
            out.append("| Phase | Duration |")
            out.append("| --- | ---: |")
            for name, dur in phases:
                out.append(f"| {md_escape(name)} | {dur:.3f}s |")
            out.append(f"| **total** | **{total_sec:.3f}s** |")
            out.append("")
        if scope:
            out.append("| Rule | Scoped items |")
            out.append("| --- | ---: |")
            for rule in sorted(scope):
                count = _nonneg_int(scope.get(rule), 0)
                out.append(f"| {md_code(rule, in_table=True)} | {count:,} |")
            out.append("")
        out.append("</details>")
        out.append("")

    if annotations_result is not None and annotations_result.omitted > 0:
        emitted = len(annotations_result.lines)
        total_ann = annotations_result.total_candidates
        out.append(
            f"_Inline annotations: emitted {emitted:,} of {total_ann:,} "
            "(errors prioritized, capped to GitHub Actions limits)._"
        )
        out.append("")

    markdown = "\n".join(out).rstrip() + "\n"
    return _enforce_summary_budget(markdown)


def render_failure_summary(exit_code: int, stderr_text: str, ctx: RunContext) -> str:
    """Render a safe Markdown summary when grasp fails before producing JSON."""
    out = [
        f"## grasp check: Failed (`exit {exit_code}`)",
        "",
        "**Verdict:** grasp check exited before producing a JSON report.",
        "",
        "| Metric | Value |",
        "| --- | --- |",
        f"| Verdict | **Failed** (`exit {exit_code}`) |",
        f"| Configuration | profile {md_code(ctx.profile, in_table=True)}, rules {md_code(ctx.rules, in_table=True)} |",
        "",
    ]
    cleaned_err = strip_unsafe_chars(stderr_text, keep_newlines=True).strip()
    if cleaned_err:
        out.append("### Error output")
        out.append("")
        out.append(md_code_block(cleaned_err))
        out.append("")
    return _enforce_summary_budget("\n".join(out).rstrip() + "\n")


def _enforce_summary_budget(markdown: str, max_bytes: int = MAX_SUMMARY_BYTES) -> str:
    encoded = markdown.encode("utf-8")
    if len(encoded) <= max_bytes:
        return markdown
    notice = "\n\n_Summary truncated to stay within GitHub Actions step summary size limits._\n"
    budget = max(0, max_bytes - len(notice.encode("utf-8")))
    truncated = encoded[:budget].decode("utf-8", errors="ignore").rstrip()
    return truncated + notice


def render_text_report(report: dict[str, Any], exit_code: int, ctx: RunContext) -> str:
    """Render a clean, workflow-command-safe text report matching grasp's CLI style."""
    new_findings = _as_finding_list(report.get("new"))
    unknowns = _as_finding_list(report.get("unknown"))
    vacuous = _as_str_list(report.get("vacuous"))
    not_run = _as_str_list(report.get("not_run"))
    parse_errors = _as_str_list(report.get("parse_errors"))
    missing_externals = _as_str_list(report.get("missing_externals"))
    warnings = _as_str_list(report.get("warnings"))
    accepted = _nonneg_int(report.get("accepted"), 0)
    fixed = _nonneg_int(report.get("fixed"), 0)
    scope = report.get("scope") if isinstance(report.get("scope"), dict) else {}
    total_sec, _, _, _ = _extract_timings(report)

    lines: list[str] = []

    if unknowns:
        for rule, items in _group_findings(unknowns):
            title = single_line(items[0].get("title", ""), max_len=160)
            lines.append(safe_log_line(f"undecided[{single_line(rule, 80)}]: {title}"))
            for item in items[:10]:
                loc = display_location(item.get("path"), item.get("line"), ctx.root, ctx.workspace)
                code = single_line(item.get("snippet", ""), max_len=80) or readable_subject(
                    item.get("subject", "")
                )
                lines.append(safe_log_line(f"  {loc}  {code}"))
            if len(items) > 10:
                lines.append(f"  and {len(items) - 10} more")
            lines.append("  grasp cannot tell whether these break the rule")
            lines.append("")

    # Warnings first, then errors, matching grasp text.rs (errors closest to bottom).
    groups = _group_findings(new_findings)
    groups.sort(
        key=lambda pair: (
            0 if _severity_label(pair[1][0].get("severity", "")) != "error" else 1,
            pair[0],
        )
    )
    for rule, items in groups:
        first = items[0]
        sev = _severity_label(first.get("severity", ""))
        title = single_line(first.get("title", ""), max_len=160)
        fix = single_line(first.get("fix", ""), max_len=240)
        lines.append(safe_log_line(f"{sev}[{single_line(rule, 80)}]: {title}"))
        for item in items[:10]:
            loc = finding_location(item, ctx)
            code = single_line(item.get("snippet", ""), max_len=80) or readable_subject(
                item.get("subject", "")
            )
            lines.append(safe_log_line(f"  {loc}  {code}"))
        if len(items) > 10:
            lines.append(f"  and {len(items) - 10} more")
        if fix:
            lines.append(safe_log_line(f"  fix: {fix}"))
        lines.append("")

    had_problems = False
    for warn in warnings:
        lines.append(safe_log_line(f"warning: {single_line(warn, max_len=240)}"))
        had_problems = True
    for rule in vacuous:
        lines.append(
            safe_log_line(
                f"error[{single_line(rule, 80)}]: matches nothing in this codebase, so it checks nothing"
            )
        )
        had_problems = True
    for err in parse_errors:
        lines.append(safe_log_line(f"error: cannot parse {single_line(err, max_len=240)}"))
        had_problems = True
    for pred in missing_externals:
        lines.append(
            safe_log_line(
                f"undecided: no current facts for `{single_line(pred, 80)}`, pass them with --facts FILE"
            )
        )
        had_problems = True
    if had_problems:
        lines.append("")

    status, detail = verdict_info(
        exit_code,
        new_findings,
        unknowns,
        vacuous=vacuous,
        parse_errors=parse_errors,
        missing_externals=missing_externals,
    )
    lines.append(safe_log_line(f"{status}: {detail}"))

    rules_checked = len((set(scope) | set(vacuous)) - set(not_run))
    meta_parts = [f"{_plural(rules_checked, 'rule')} in {total_sec:.2f}s"]
    if accepted > 0:
        meta_parts.append(f"{_plural(accepted, 'known finding')} in the baseline")
    if fixed > 0:
        meta_parts.append(f"{_plural(fixed, 'baseline entry', 'baseline entries')} no longer needed")
    if not_run:
        meta_parts.append(f"{_plural(len(not_run), 'more rule')} with --base REV")
    lines.append(", ".join(meta_parts))
    return "\n".join(lines) + "\n"


def report_from_sarif(sarif_text: str, exit_code: int) -> dict[str, Any] | None:
    """Fallback conversion from SARIF 2.1.0 if JSON report data is unavailable."""
    try:
        doc = json.loads(sarif_text)
    except json.JSONDecodeError:
        return None
    if not isinstance(doc, dict):
        return None
    runs = doc.get("runs")
    if not isinstance(runs, list) or not runs or not isinstance(runs[0], dict):
        return None
    run0 = runs[0]
    rules_meta: dict[str, dict[str, str]] = {}
    driver = (run0.get("tool") or {}).get("driver") if isinstance(run0.get("tool"), dict) else None
    if isinstance(driver, dict) and isinstance(driver.get("rules"), list):
        for r in driver["rules"]:
            if not isinstance(r, dict) or not r.get("id"):
                continue
            rid = str(r["id"])
            rules_meta[rid] = {
                "title": str((r.get("shortDescription") or {}).get("text", "")),
                "why": str((r.get("fullDescription") or {}).get("text", "")),
                "fix": str((r.get("help") or {}).get("text", "")),
                "severity": str((r.get("defaultConfiguration") or {}).get("level", "error")),
            }
    new_findings: list[dict[str, Any]] = []
    unknowns: list[dict[str, Any]] = []
    for res in run0.get("results") or []:
        if not isinstance(res, dict):
            continue
        rid = str(res.get("ruleId", ""))
        meta = rules_meta.get(rid, {})
        level = str(res.get("level", meta.get("severity", "error")))
        msg = str((res.get("message") or {}).get("text", ""))
        path, line, snippet = "", 0, ""
        locs = res.get("locations")
        if isinstance(locs, list) and locs and isinstance(locs[0], dict):
            phys = locs[0].get("physicalLocation") or {}
            path = unquote(str((phys.get("artifactLocation") or {}).get("uri", "")))
            region = phys.get("region") or {}
            line = _positive_int(region.get("startLine")) or 0
            snippet = str((region.get("snippet") or {}).get("text", ""))
        entry = {
            "rule": rid,
            "severity": level,
            "title": meta.get("title", msg),
            "why": meta.get("why", ""),
            "fix": meta.get("fix", ""),
            "subject": "",
            "path": path,
            "line": line,
            "snippet": snippet,
        }
        if level == "note" and msg.startswith("Could not decide rule"):
            unknowns.append(entry)
        else:
            new_findings.append(entry)
    return {
        "exit": exit_code,
        "new": new_findings,
        "accepted": 0,
        "fixed": 0,
        "unknown": unknowns,
        "vacuous": [],
        "not_run": [],
        "parse_errors": [],
        "missing_externals": [],
        "warnings": [],
        "scope": {},
        "timings": {},
    }


def _parse_bool(raw: str | None, default: bool) -> bool:
    if raw is None or raw.strip() == "":
        return default
    val = raw.strip().lower()
    if val in ("true", "1", "yes", "on"):
        return True
    if val in ("false", "0", "no", "off"):
        return False
    return default


def _parse_max_annotations(raw: str | None) -> int:
    if raw is None or raw.strip() == "":
        return DEFAULT_MAX_ANNOTATIONS
    try:
        parsed = int(raw.strip())
    except ValueError:
        return DEFAULT_MAX_ANNOTATIONS
    return max(0, parsed)


def _write_step_summary(summary_path: str, content: str) -> None:
    if not summary_path:
        return
    try:
        path = Path(summary_path)
        if path.parent and str(path.parent) not in ("", "."):
            path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("a", encoding="utf-8") as fh:
            fh.write(content)
            if not content.endswith("\n"):
                fh.write("\n")
    except OSError as exc:
        sys.stderr.write(f"grasp github summary warning: could not write step summary: {exc}\n")


def _build_grasp_args(
    grasp_bin: str,
    *,
    rules: str,
    profile: str,
    cache: bool,
    base: str,
    facts: str,
    fmt: str,
    root: str,
) -> list[str]:
    args = [grasp_bin, "check", "--no-server"]
    if rules:
        args.extend(["--rules", rules])
    if profile:
        args.extend(["--profile", profile])
    if not cache:
        args.append("--no-cache")
    if base:
        args.extend(["--base", base])
    if facts:
        args.extend(["--facts", facts])
    if fmt:
        args.extend(["--format", fmt])
    args.append(root or ".")
    return args


def _invoke_grasp(
    args: list[str], env: dict[str, str]
) -> tuple[int, str, str]:
    try:
        proc = subprocess.run(
            args,
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            check=False,
        )
        return proc.returncode, proc.stdout, proc.stderr
    except FileNotFoundError:
        return 127, "", f"grasp binary not found: {args[0]}\n"
    except OSError as exc:
        return 2, "", f"failed to run grasp: {exc}\n"


def _emit_report_outputs(
    report: dict[str, Any] | None,
    exit_code: int,
    stderr_text: str,
    ctx: RunContext,
    *,
    enable_summary: bool,
    enable_annotations: bool,
    max_annotations: int,
    summary_path: str,
) -> None:
    ann_result: AnnotationResult | None = None
    if enable_annotations:
        if report is not None:
            ann_result = render_annotations(report, exit_code, ctx, max_annotations=max_annotations)
        elif exit_code != 0:
            ann_result = render_failure_annotations(
                exit_code, stderr_text, max_annotations=max_annotations
            )
    if enable_summary and summary_path:
        if report is not None:
            summary_md = render_markdown_summary(
                report, exit_code, ctx, annotations_result=ann_result
            )
        else:
            summary_md = render_failure_summary(exit_code, stderr_text, ctx)
        _write_step_summary(summary_path, summary_md)
    if ann_result and ann_result.lines:
        sys.stdout.write("\n".join(ann_result.lines) + "\n")
        sys.stdout.flush()


def _parse_json_report(raw: str) -> dict[str, Any] | None:
    if not raw.strip():
        return None
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError:
        return None
    return parsed if isinstance(parsed, dict) else None


def run_action_from_env(environ: dict[str, str] | None = None) -> int:
    """Execute grasp check using action.yml environment variables and preserve exit code."""
    env = dict(os.environ if environ is None else environ)
    grasp_bin = env.get("GRASP_BIN", "").strip() or "grasp"
    rules = env.get("INPUT_RULES", ".grasp")
    base = env.get("INPUT_BASE", "")
    profile = env.get("INPUT_PROFILE", "balanced")
    fmt = env.get("INPUT_FORMAT", "text") or "text"
    sarif_file = env.get("INPUT_SARIF_FILE", "")
    facts = env.get("INPUT_FACTS", "")
    cache = _parse_bool(env.get("INPUT_CACHE"), default=False)
    root = env.get("INPUT_ROOT", ".") or "."
    enable_summary = _parse_bool(env.get("INPUT_SUMMARY"), default=True)
    enable_annotations = _parse_bool(env.get("INPUT_ANNOTATIONS"), default=True)
    max_annotations = _parse_max_annotations(env.get("INPUT_MAX_ANNOTATIONS"))
    summary_path = env.get("GITHUB_STEP_SUMMARY", "")
    workspace = env.get("GITHUB_WORKSPACE", "")

    if cache:
        runner_temp = env.get("RUNNER_TEMP", "")
        if runner_temp and not env.get("GRASP_CACHE_DIR"):
            env["GRASP_CACHE_DIR"] = os.path.join(runner_temp, "grasp-cache")

    ctx = RunContext(
        profile=profile,
        base=base,
        root=root,
        rules=rules,
        facts=facts,
        sarif_file=sarif_file,
        workspace=workspace,
    )

    want_rich = enable_summary or enable_annotations

    # Mode 1: sarif-file set or format == sarif
    if sarif_file or fmt == "sarif":
        sarif_args = _build_grasp_args(
            grasp_bin,
            rules=rules,
            profile=profile,
            cache=cache,
            base=base,
            facts=facts,
            fmt="sarif",
            root=root,
        )
        code, sarif_out, sarif_err = _invoke_grasp(sarif_args, env)
        if sarif_file:
            target = Path(sarif_file)
            if target.parent and str(target.parent) not in ("", "."):
                target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(sarif_out, encoding="utf-8")
        elif sarif_out:
            sys.stdout.write(sarif_out)
            if not sarif_out.endswith("\n"):
                sys.stdout.write("\n")
            sys.stdout.flush()
        if sarif_err:
            sys.stderr.write(sarif_err)
            sys.stderr.flush()

        if want_rich:
            report: dict[str, Any] | None = None
            if sarif_out.strip():
                json_args = _build_grasp_args(
                    grasp_bin,
                    rules=rules,
                    profile=profile,
                    cache=cache,
                    base=base,
                    facts=facts,
                    fmt="json",
                    root=root,
                )
                _, json_out, _ = _invoke_grasp(json_args, env)
                report = _parse_json_report(json_out) or report_from_sarif(sarif_out, code)
            _emit_report_outputs(
                report,
                code,
                sarif_err,
                ctx,
                enable_summary=enable_summary,
                enable_annotations=enable_annotations,
                max_annotations=max_annotations,
                summary_path=summary_path,
            )
        return code

    # Mode 2: format == json
    if fmt == "json":
        json_args = _build_grasp_args(
            grasp_bin,
            rules=rules,
            profile=profile,
            cache=cache,
            base=base,
            facts=facts,
            fmt="json",
            root=root,
        )
        code, stdout_text, stderr_text = _invoke_grasp(json_args, env)
        if stdout_text:
            sys.stdout.write(stdout_text)
            if not stdout_text.endswith("\n"):
                sys.stdout.write("\n")
            sys.stdout.flush()
        if stderr_text:
            sys.stderr.write(stderr_text)
            sys.stderr.flush()
        if want_rich:
            report = _parse_json_report(stdout_text)
            _emit_report_outputs(
                report,
                code,
                stderr_text,
                ctx,
                enable_summary=enable_summary,
                enable_annotations=enable_annotations,
                max_annotations=max_annotations,
                summary_path=summary_path,
            )
        return code

    # Mode 3: format == text
    if fmt == "text":
        if not want_rich:
            text_args = _build_grasp_args(
                grasp_bin,
                rules=rules,
                profile=profile,
                cache=cache,
                base=base,
                facts=facts,
                fmt="text",
                root=root,
            )
            code, stdout_text, stderr_text = _invoke_grasp(text_args, env)
            if stdout_text:
                sys.stdout.write(stdout_text)
                sys.stdout.flush()
            if stderr_text:
                sys.stderr.write(stderr_text)
                sys.stderr.flush()
            return code

        json_args = _build_grasp_args(
            grasp_bin,
            rules=rules,
            profile=profile,
            cache=cache,
            base=base,
            facts=facts,
            fmt="json",
            root=root,
        )
        code, stdout_text, stderr_text = _invoke_grasp(json_args, env)
        if stderr_text:
            sys.stderr.write(stderr_text)
            sys.stderr.flush()
        report = _parse_json_report(stdout_text)
        if report is not None:
            sys.stdout.write(render_text_report(report, code, ctx))
            sys.stdout.flush()
        elif stdout_text:
            for line in stdout_text.splitlines():
                sys.stdout.write(safe_log_line(line) + "\n")
            sys.stdout.flush()
        _emit_report_outputs(
            report,
            code,
            stderr_text,
            ctx,
            enable_summary=enable_summary,
            enable_annotations=enable_annotations,
            max_annotations=max_annotations,
            summary_path=summary_path,
        )
        return code

    # Pass through compiler diagnostics or the CLI usage error for an unknown format.
    pass_args = _build_grasp_args(
        grasp_bin,
        rules=rules,
        profile=profile,
        cache=cache,
        base=base,
        facts=facts,
        fmt=fmt,
        root=root,
    )
    code, stdout_text, stderr_text = _invoke_grasp(pass_args, env)
    if stdout_text:
        for line in stdout_text.splitlines():
            sys.stdout.write(safe_log_line(line) + "\n")
        sys.stdout.flush()
    if stderr_text:
        sys.stderr.write(stderr_text)
        sys.stderr.flush()
    if want_rich:
        report = None
        if fmt == "gcc":
            json_args = _build_grasp_args(
                grasp_bin, rules=rules, profile=profile, cache=cache, base=base,
                facts=facts, fmt="json", root=root,
            )
            _, detail, _ = _invoke_grasp(json_args, env)
            report = _parse_json_report(detail)
        _emit_report_outputs(
            report,
            code,
            stderr_text,
            ctx,
            enable_summary=enable_summary,
            enable_annotations=enable_annotations,
            max_annotations=max_annotations,
            summary_path=summary_path,
        )
    return code


def _cmd_render(args: argparse.Namespace) -> int:
    raw = (
        Path(args.input).read_text(encoding="utf-8", errors="replace")
        if args.input
        else sys.stdin.read()
    )
    report = _parse_json_report(raw)
    if report is None:
        sys.stderr.write("error: input is not a valid grasp JSON report\n")
        return 2
    exit_code = args.exit_code if args.exit_code is not None else _nonneg_int(report.get("exit"), 0)
    ctx = RunContext(
        profile=args.profile,
        base=args.base,
        root=args.root,
        rules=args.rules,
        workspace=os.environ.get("GITHUB_WORKSPACE", ""),
    )
    ann_result = (
        render_annotations(report, exit_code, ctx, max_annotations=args.max_annotations)
        if args.annotations
        else None
    )
    summary_md = render_markdown_summary(report, exit_code, ctx, annotations_result=ann_result)
    if args.summary_out:
        _write_step_summary(args.summary_out, summary_md)
    else:
        sys.stdout.write(summary_md)
    if ann_result and ann_result.lines:
        target = sys.stdout if args.summary_out else sys.stderr
        target.write("\n".join(ann_result.lines) + "\n")
    return exit_code


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="github_summary.py",
        description="Render GitHub Actions step summaries and safe inline annotations for grasp.",
    )
    sub = parser.add_subparsers(dest="cmd", required=True)
    sub.add_parser("run", help="Run grasp check using action.yml INPUT_* environment variables.")

    render_p = sub.add_parser("render", help="Render summary/annotations from a grasp JSON report.")
    render_p.add_argument("--input", default="", help="Path to grasp JSON file (defaults to stdin).")
    render_p.add_argument("--summary-out", default="", help="Append Markdown summary to this file.")
    render_p.add_argument("--exit-code", type=int, default=None, help="Override exit code.")
    render_p.add_argument("--profile", default="balanced")
    render_p.add_argument("--base", default="")
    render_p.add_argument("--root", default=".")
    render_p.add_argument("--rules", default=".grasp")
    render_p.add_argument("--annotations", action="store_true", help="Emit inline annotations.")
    render_p.add_argument("--max-annotations", type=int, default=DEFAULT_MAX_ANNOTATIONS)

    parsed = parser.parse_args(argv)
    try:
        return run_action_from_env() if parsed.cmd == "run" else _cmd_render(parsed)
    except OSError as exc:
        # Not 1, which says that a rule was broken.
        sys.stderr.write(f"error: {exc}\n")
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
