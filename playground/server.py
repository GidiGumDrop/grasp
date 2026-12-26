#!/usr/bin/env python3
"""Local loopback playground server for grasp rules.

Invokes the real `grasp` binary inside isolated temporary directories with
strict loopback binding, Host/Origin validation, POST-only API endpoints,
size/time/concurrency limits, and zero execution of user source code.
"""

from __future__ import annotations

import argparse
import ipaddress
import json
import os
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

PLAYGROUND_DIR = Path(__file__).resolve().parent
STATIC_DIR = PLAYGROUND_DIR / "static"
EXAMPLES_PATH = PLAYGROUND_DIR / "examples.json"
REPO_ROOT = PLAYGROUND_DIR.parent

DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 8765

MAX_BODY_BYTES = 131_072       # 128 KiB JSON request body cap
MAX_CODE_BYTES = 65_536        # 64 KiB per snippet
MAX_RULE_BYTES = 65_536        # 64 KiB per rule file
MAX_LINES = 2_000              # max lines per file
MAX_FACTS_RETURNED = 600       # cap parsed facts sent to browser
MAX_CONCURRENCY = 4            # concurrent grasp subprocess cap
GRASP_TIMEOUT_SECS = 5.0       # per-invocation timeout
GRASP_MAX_MEMORY_MB = 256      # --max-memory-mb passed to grasp check

ALLOWED_EXTENSIONS = frozenset({
    ".py", ".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".go",
    ".sh", ".bash", ".bats",
})
DEFAULT_FILENAMES = {
    "python": "app.py",
    "rust": "src/lib.rs",
    "typescript": "app.ts",
    "go": "main.go",
    "bash": "app.sh",
}
SAFE_FILENAME_RE = re.compile(r"^[A-Za-z0-9_][A-Za-z0-9_./-]{0,79}$")
SAFE_SLUG_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,47}$")
SAFE_RULE_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$")
FACT_HEAD_RE = re.compile(r"^([a-z_][a-z0-9_]*)\((.*)\)\.$")
AT_LINE_RE = re.compile(r'at\("([^"]*)",(\d+),(\d+)\)')
RULE_ID_RE = re.compile(r'^\s*rule\(\s*"([A-Za-z0-9_.-]+)"\s*,', re.MULTILINE)

CONTENT_TYPES = {
    ".html": "text/html; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".svg": "image/svg+xml",
}

CSP_HEADER = (
    "default-src 'self'; "
    "script-src 'self'; "
    "style-src 'self'; "
    "img-src 'self' data:; "
    "font-src 'self'; "
    "connect-src 'self'; "
    "base-uri 'none'; "
    "frame-ancestors 'none'; "
    "form-action 'self'"
)


def is_loopback_host(host: str) -> bool:
    """Return True only for loopback hostnames/addresses."""
    cleaned = host.strip().lower()
    if cleaned in ("localhost", "127.0.0.1", "::1", "[::1]"):
        return True
    unbracketed = cleaned[1:-1] if cleaned.startswith("[") and cleaned.endswith("]") else cleaned
    try:
        return ipaddress.ip_address(unbracketed).is_loopback
    except ValueError:
        return False


def resolve_grasp_binary(explicit_path: str | None = None) -> Path:
    """Resolve the grasp binary: explicit flag -> PATH -> target/release/grasp."""
    candidates: list[tuple[str, Path]] = []

    if explicit_path:
        p = Path(explicit_path).expanduser().resolve()
        if not p.is_file() or not os.access(p, os.X_OK):
            raise FileNotFoundError(f"grasp binary not executable at --grasp path: {p}")
        return p

    on_path = shutil.which("grasp")
    if on_path:
        candidates.append(("PATH", Path(on_path).resolve()))

    repo_bin = REPO_ROOT / "target" / "release" / "grasp"
    candidates.append(("target/release/grasp", repo_bin))

    for _source, cand in candidates:
        if cand.is_file() and os.access(cand, os.X_OK):
            return cand

    raise FileNotFoundError(
        "Could not find an executable `grasp` binary. "
        "Pass --grasp /path/to/grasp, put `grasp` on PATH, or build target/release/grasp."
    )


def validate_filename(raw: Any, language: str = "python") -> str:
    """Validate and normalize a safe relative source filename."""
    if raw is None or (isinstance(raw, str) and not raw.strip()):
        return DEFAULT_FILENAMES.get(language, "app.py")
    if not isinstance(raw, str):
        raise ValueError("filename must be a string")
    name = raw.strip()
    if not SAFE_FILENAME_RE.match(name):
        raise ValueError("filename contains disallowed characters or is too long")
    if "\\" in name or name.startswith("/") or ".." in name.split("/"):
        raise ValueError("filename must be a safe relative path without traversal")
    parts = name.split("/")
    if len(parts) > 4:
        raise ValueError("filename path depth exceeds limit (4)")
    for part in parts:
        if not part or part in (".", "..") or part.startswith("."):
            raise ValueError("filename segments must not be empty or hidden")
    suffix = Path(name).suffix.lower()
    if suffix not in ALLOWED_EXTENSIONS:
        allowed = ", ".join(sorted(ALLOWED_EXTENSIONS))
        raise ValueError(f"unsupported file extension '{suffix}'; allowed: {allowed}")
    return name


def validate_slug(raw: Any, default: str) -> str:
    """Validate a fixture folder or rule slug."""
    if raw is None or (isinstance(raw, str) and not raw.strip()):
        return default
    if not isinstance(raw, str):
        raise ValueError("slug must be a string")
    slug = raw.strip().lower()
    if not SAFE_SLUG_RE.match(slug):
        raise ValueError("slug must match [a-z0-9][a-z0-9_-]{0,47}")
    return slug


def validate_text_input(value: Any, field: str, max_bytes: int) -> str:
    """Ensure a string input is within byte and line limits."""
    if not isinstance(value, str):
        raise ValueError(f"{field} must be a string")
    encoded = value.encode("utf-8")
    if len(encoded) > max_bytes:
        raise ValueError(f"{field} exceeds {max_bytes} byte limit")
    if value.count("\n") + 1 > MAX_LINES:
        raise ValueError(f"{field} exceeds {MAX_LINES} line limit")
    return value


def extract_rule_id(rule_text: str) -> str:
    """Extract the first declared rule ID from .lp source, falling back to 'custom-rule'."""
    match = RULE_ID_RE.search(rule_text)
    if match:
        candidate = match.group(1)
        if SAFE_RULE_ID_RE.match(candidate):
            return candidate
    return "custom-rule"


def validate_rule_id(raw: Any, default: str) -> str:
    """Validate a rule ID, which names the directory of its fixtures."""
    if raw is None or (isinstance(raw, str) and not raw.strip()):
        return default
    if not isinstance(raw, str) or not SAFE_RULE_ID_RE.match(raw.strip()):
        raise ValueError("rule_id must match [A-Za-z0-9][A-Za-z0-9_.-]{0,63}")
    return raw.strip()


def parse_facts_output(stdout: str, limit: int = MAX_FACTS_RETURNED) -> tuple[list[dict[str, Any]], bool]:
    """Parse `grasp facts --path` output into structured fact objects."""
    facts: list[dict[str, Any]] = []
    truncated = False
    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if len(facts) >= limit:
            truncated = True
            break
        match = FACT_HEAD_RE.match(line)
        if not match:
            continue
        predicate = match.group(1)
        args = match.group(2)
        at_match = AT_LINE_RE.search(args)
        fact_line = int(at_match.group(2)) if at_match else None
        fact_path = at_match.group(1) if at_match else None
        facts.append({
            "raw": line,
            "predicate": predicate,
            "args": args,
            "path": fact_path,
            "line": fact_line,
        })
    return facts, truncated


def build_clean_env(tmpdir: Path) -> dict[str, str]:
    """Build a minimal environment for the grasp subprocess."""
    return {
        "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
        "HOME": str(tmpdir),
        "NO_COLOR": "1",
        "LANG": "C.UTF-8",
    }


def write_isolated_file(root: Path, rel_path: str, content: str) -> Path:
    """Write a file strictly inside `root`, asserting no path escape."""
    root_resolved = root.resolve()
    target = (root_resolved / rel_path).resolve()
    if not target.is_relative_to(root_resolved):
        raise ValueError("path escapes temporary workspace")
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_text(content, encoding="utf-8")
    return target


def classify_verdict(exit_code: int, findings: list[dict[str, Any]], rule_error: str | None) -> str:
    """Map grasp check exit code and findings to a semantic verdict."""
    if rule_error or exit_code == 2:
        return "error"
    if exit_code == 3:
        return "unknown"
    if exit_code == 1:
        return "fail"
    if findings:
        severities = {f.get("severity") for f in findings}
        if "error" in severities:
            return "fail"
        return "warn"
    return "pass"


def run_grasp_evaluate(
    grasp_bin: Path,
    filename: str,
    code: str,
    rule: str,
    include_facts: bool = True,
    expected: str = "any",
) -> dict[str, Any]:
    """Run grasp check (and optionally grasp facts) in an isolated temp workspace."""
    with tempfile.TemporaryDirectory(prefix="grasp-play-") as tmp:
        root = Path(tmp)
        os.chmod(root, 0o700)
        write_isolated_file(root, ".grasp/playground.lp", rule)
        write_isolated_file(root, filename, code)
        env = build_clean_env(root)

        check_cmd = [
            str(grasp_bin),
            "check",
            "--no-server",
            "--no-cache",
            "--color",
            "never",
            "--max-memory-mb",
            str(GRASP_MAX_MEMORY_MB),
            "--format",
            "json",
            ".",
        ]
        try:
            proc = subprocess.run(
                check_cmd,
                cwd=root,
                env=env,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=GRASP_TIMEOUT_SECS,
                check=False,
            )
        except subprocess.TimeoutExpired:
            return {
                "ok": False,
                "error": f"grasp timed out after {GRASP_TIMEOUT_SECS:.1f}s",
            }

        parsed: dict[str, Any] = {}
        rule_error: str | None = None
        if proc.stdout.strip():
            try:
                parsed = json.loads(proc.stdout)
            except json.JSONDecodeError:
                rule_error = proc.stdout.strip()
        if not parsed and proc.stderr.strip():
            rule_error = proc.stderr.strip()
        elif proc.returncode == 2 and proc.stderr.strip():
            rule_error = proc.stderr.strip()

        findings = parsed.get("new", []) if isinstance(parsed, dict) else []
        vacuous = parsed.get("vacuous", []) if isinstance(parsed, dict) else []
        unknown = parsed.get("unknown", []) if isinstance(parsed, dict) else []
        parse_errors = parsed.get("parse_errors", []) if isinstance(parsed, dict) else []
        warnings = parsed.get("warnings", []) if isinstance(parsed, dict) else []
        scope = parsed.get("scope", {}) if isinstance(parsed, dict) else {}
        timings = parsed.get("timings", {}) if isinstance(parsed, dict) else {}

        facts: list[dict[str, Any]] = []
        facts_truncated = False
        facts_error: str | None = None

        if include_facts:
            facts_cmd = [
                str(grasp_bin),
                "facts",
                "--color",
                "never",
                "--path",
                filename,
            ]
            try:
                fproc = subprocess.run(
                    facts_cmd,
                    cwd=root,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    text=True,
                    timeout=GRASP_TIMEOUT_SECS,
                    check=False,
                )
                if fproc.returncode == 0:
                    facts, facts_truncated = parse_facts_output(fproc.stdout)
                elif fproc.stderr.strip():
                    facts_error = fproc.stderr.strip()
            except subprocess.TimeoutExpired:
                facts_error = f"grasp facts timed out after {GRASP_TIMEOUT_SECS:.1f}s"

        actual = classify_verdict(proc.returncode, findings, rule_error)
        expected_norm = expected if expected in ("pass", "fail", "warn", "any") else "any"
        matched = True if expected_norm == "any" else (actual == expected_norm)

        return {
            "ok": True,
            "exit_code": proc.returncode,
            "status": actual,
            "findings": findings,
            "vacuous": vacuous,
            "unknown": unknown,
            "parse_errors": parse_errors,
            "warnings": warnings,
            "scope": scope,
            "timings": timings,
            "rule_error": rule_error,
            "facts": facts,
            "facts_truncated": facts_truncated,
            "facts_error": facts_error,
            "verdict": {
                "expected": expected_norm,
                "actual": actual,
                "matched": matched,
            },
        }


def run_grasp_test_fixtures(
    grasp_bin: Path,
    rule_id: str,
    rule: str,
    filename: str,
    good_code: str,
    bad_code: str,
    good_name: str,
    bad_name: str,
) -> dict[str, Any]:
    """Assemble a .grasp/ rule + good/bad fixture tree and run real `grasp test`."""
    with tempfile.TemporaryDirectory(prefix="grasp-test-") as tmp:
        root = Path(tmp)
        os.chmod(root, 0o700)
        write_isolated_file(root, f".grasp/{rule_id}.lp", rule)
        write_isolated_file(root, f".grasp/fixtures/{rule_id}/good-{good_name}/{filename}", good_code)
        write_isolated_file(root, f".grasp/fixtures/{rule_id}/bad-{bad_name}/{filename}", bad_code)
        env = build_clean_env(root)

        cmd = [str(grasp_bin), "test", "--color", "never", "."]
        try:
            proc = subprocess.run(
                cmd,
                cwd=root,
                env=env,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=GRASP_TIMEOUT_SECS,
                check=False,
            )
        except subprocess.TimeoutExpired:
            return {
                "ok": False,
                "error": f"grasp test timed out after {GRASP_TIMEOUT_SECS:.1f}s",
            }

        return {
            "ok": True,
            "passed": proc.returncode == 0,
            "exit_code": proc.returncode,
            "output": proc.stdout.strip(),
            "stderr": proc.stderr.strip(),
            "rule_id": rule_id,
        }


def parse_host_header(host_header: str) -> tuple[str, int | None]:
    """Parse an HTTP Host header into (hostname, port)."""
    raw = host_header.strip()
    if not raw:
        raise ValueError("missing Host header")
    if raw.startswith("["):
        end = raw.find("]")
        if end == -1:
            raise ValueError("malformed IPv6 Host header")
        host = raw[: end + 1]
        rest = raw[end + 1 :]
        if not rest:
            return host, None
        if not rest.startswith(":"):
            raise ValueError("malformed Host port")
        return host, int(rest[1:])
    if ":" in raw:
        host, port_s = raw.rsplit(":", 1)
        return host, int(port_s)
    return raw, None


def is_allowed_origin_url(url: str, expected_port: int) -> bool:
    """Return True if an Origin or Referer URL points strictly to this loopback server."""
    try:
        parts = urlsplit(url.strip())
        port = parts.port if parts.port is not None else 80
    except ValueError:
        return False
    if parts.scheme != "http" or not parts.hostname:
        return False
    if not is_loopback_host(parts.hostname):
        return False
    return port == expected_port


class PlaygroundHTTPServer(ThreadingHTTPServer):
    """Loopback ThreadingHTTPServer carrying grasp configuration and concurrency limits."""

    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, server_address: tuple[str, int], grasp_bin: Path) -> None:
        self.grasp_bin = grasp_bin
        self.semaphore = threading.BoundedSemaphore(MAX_CONCURRENCY)
        if ":" in server_address[0]:
            self.address_family = socket.AF_INET6
        super().__init__(server_address, PlaygroundRequestHandler)


class PlaygroundRequestHandler(BaseHTTPRequestHandler):
    """Hardened HTTP request handler for static playground assets and POST-only API."""

    protocol_version = "HTTP/1.1"
    server: PlaygroundHTTPServer

    def log_message(self, format: str, *args: Any) -> None:
        # Keep logs concise and avoid leaking query/header secrets.
        sys.stderr.write(f"[playground] {self.address_string()} - {format % args}\n")

    def _send_security_headers(self, no_store: bool = False) -> None:
        self.send_header("Content-Security-Policy", CSP_HEADER)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header("Referrer-Policy", "no-referrer")
        if no_store:
            self.send_header("Cache-Control", "no-store")

    def _send_json(self, status: HTTPStatus, payload: dict[str, Any]) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self._send_security_headers(no_store=True)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _send_error_json(self, status: HTTPStatus, message: str, extra_headers: dict[str, str] | None = None) -> None:
        self.close_connection = True
        body = json.dumps({"ok": False, "error": message}).encode("utf-8")
        self.send_response(status)
        self._send_security_headers(no_store=True)
        self.send_header("Connection", "close")
        if extra_headers:
            for k, v in extra_headers.items():
                self.send_header(k, v)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _validate_host(self) -> bool:
        host_header = self.headers.get("Host")
        if not host_header:
            self._send_error_json(HTTPStatus.FORBIDDEN, "Missing Host header")
            return False
        try:
            hostname, port = parse_host_header(host_header)
        except ValueError:
            self._send_error_json(HTTPStatus.FORBIDDEN, "Invalid Host header")
            return False
        bound_port = self.server.server_address[1]
        effective_port = port if port is not None else 80
        if not is_loopback_host(hostname) or effective_port != bound_port:
            self._send_error_json(HTTPStatus.FORBIDDEN, "Disallowed Host header")
            return False
        return True

    def _validate_api_origin(self) -> bool:
        bound_port = self.server.server_address[1]
        sec_fetch = self.headers.get("Sec-Fetch-Site")
        if sec_fetch and sec_fetch.strip().lower() not in ("same-origin", "none"):
            self._send_error_json(HTTPStatus.FORBIDDEN, "Cross-site request blocked")
            return False

        origin = self.headers.get("Origin")
        referer = self.headers.get("Referer")
        if origin is not None:
            if not is_allowed_origin_url(origin, bound_port):
                self._send_error_json(HTTPStatus.FORBIDDEN, "Disallowed Origin header")
                return False
            return True

        if referer is not None:
            if not is_allowed_origin_url(referer, bound_port):
                self._send_error_json(HTTPStatus.FORBIDDEN, "Disallowed Referer header")
                return False
            return True

        self._send_error_json(HTTPStatus.FORBIDDEN, "Missing Origin or Referer header")
        return False

    def _read_json_body(self) -> dict[str, Any] | None:
        content_type = self.headers.get("Content-Type", "")
        if not content_type.lower().split(";")[0].strip() == "application/json":
            self._send_error_json(HTTPStatus.UNSUPPORTED_MEDIA_TYPE, "Content-Type must be application/json")
            return None

        cl_raw = self.headers.get("Content-Length")
        if cl_raw is None:
            self._send_error_json(HTTPStatus.LENGTH_REQUIRED, "Content-Length header is required")
            return None
        try:
            length = int(cl_raw)
        except ValueError:
            self._send_error_json(HTTPStatus.BAD_REQUEST, "Invalid Content-Length header")
            return None
        if length < 0 or length > MAX_BODY_BYTES:
            self._send_error_json(
                HTTPStatus.REQUEST_ENTITY_TOO_LARGE,
                f"Request body exceeds {MAX_BODY_BYTES} byte limit",
            )
            return None

        raw_bytes = self.rfile.read(length)
        if len(raw_bytes) > MAX_BODY_BYTES:
            self._send_error_json(
                HTTPStatus.REQUEST_ENTITY_TOO_LARGE,
                f"Request body exceeds {MAX_BODY_BYTES} byte limit",
            )
            return None
        try:
            data = json.loads(raw_bytes.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            self._send_error_json(HTTPStatus.BAD_REQUEST, "Malformed JSON request body")
            return None
        if not isinstance(data, dict):
            self._send_error_json(HTTPStatus.BAD_REQUEST, "JSON payload must be an object")
            return None
        return data

    def do_GET(self) -> None:
        if not self._validate_host():
            return
        path = urlsplit(self.path).path
        if path.startswith("/api/"):
            self._send_error_json(
                HTTPStatus.METHOD_NOT_ALLOWED,
                "API endpoints accept POST only",
                extra_headers={"Allow": "POST"},
            )
            return

        if path == "/" or path == "/index.html":
            target = STATIC_DIR / "index.html"
        elif path == "/examples.json":
            target = EXAMPLES_PATH
        elif path in ("/style.css", "/app.js"):
            target = STATIC_DIR / path.lstrip("/")
        else:
            self._send_error_json(HTTPStatus.NOT_FOUND, "Not found")
            return

        if not target.is_file():
            self._send_error_json(HTTPStatus.NOT_FOUND, "Asset missing")
            return

        content = target.read_bytes()
        ctype = CONTENT_TYPES.get(target.suffix.lower(), "application/octet-stream")
        self.send_response(HTTPStatus.OK)
        self._send_security_headers(no_store=False)
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def do_POST(self) -> None:
        if not self._validate_host():
            return
        path = urlsplit(self.path).path
        if not path.startswith("/api/"):
            self._send_error_json(HTTPStatus.NOT_FOUND, "Unknown endpoint")
            return
        if not self._validate_api_origin():
            return

        payload = self._read_json_body()
        if payload is None:
            return

        if path == "/api/meta":
            self._send_json(HTTPStatus.OK, {
                "ok": True,
                "binary_name": self.server.grasp_bin.name,
                "languages": ["python", "rust", "typescript", "go", "bash"],
                "limits": {
                    "max_body_bytes": MAX_BODY_BYTES,
                    "max_code_bytes": MAX_CODE_BYTES,
                    "max_rule_bytes": MAX_RULE_BYTES,
                    "max_lines": MAX_LINES,
                    "timeout_secs": GRASP_TIMEOUT_SECS,
                    "max_memory_mb": GRASP_MAX_MEMORY_MB,
                },
            })
            return

        if path not in ("/api/evaluate", "/api/test-fixtures"):
            self._send_error_json(HTTPStatus.NOT_FOUND, "Unknown API endpoint")
            return

        acquired = self.server.semaphore.acquire(blocking=False)
        if not acquired:
            self._send_error_json(
                HTTPStatus.TOO_MANY_REQUESTS,
                "Too many concurrent evaluations; please wait a moment",
            )
            return
        try:
            if path == "/api/evaluate":
                self._handle_evaluate(payload)
            else:
                self._handle_test_fixtures(payload)
        finally:
            self.server.semaphore.release()

    def _handle_evaluate(self, payload: dict[str, Any]) -> None:
        try:
            language = str(payload.get("language", "python")).lower()
            if language not in DEFAULT_FILENAMES:
                raise ValueError("language must be python, rust, typescript, go, or bash")
            filename = validate_filename(payload.get("filename"), language)
            code = validate_text_input(payload.get("code", ""), "code", MAX_CODE_BYTES)
            rule = validate_text_input(payload.get("rule", ""), "rule", MAX_RULE_BYTES)
            include_facts = bool(payload.get("include_facts", True))
            expected = str(payload.get("expected", "any")).lower()
        except ValueError as exc:
            self._send_error_json(HTTPStatus.BAD_REQUEST, str(exc))
            return

        result = run_grasp_evaluate(
            grasp_bin=self.server.grasp_bin,
            filename=filename,
            code=code,
            rule=rule,
            include_facts=include_facts,
            expected=expected,
        )
        status = HTTPStatus.OK if result.get("ok") else HTTPStatus.GATEWAY_TIMEOUT
        self._send_json(status, result)

    def _handle_test_fixtures(self, payload: dict[str, Any]) -> None:
        try:
            language = str(payload.get("language", "python")).lower()
            if language not in DEFAULT_FILENAMES:
                raise ValueError("language must be python, rust, typescript, go, or bash")
            filename = validate_filename(payload.get("filename"), language)
            rule = validate_text_input(payload.get("rule", ""), "rule", MAX_RULE_BYTES)
            good_code = validate_text_input(payload.get("good_code", ""), "good_code", MAX_CODE_BYTES)
            bad_code = validate_text_input(payload.get("bad_code", ""), "bad_code", MAX_CODE_BYTES)
            default_rule_id = extract_rule_id(rule)
            rule_id = validate_rule_id(payload.get("rule_id"), default_rule_id)
            good_name = validate_slug(payload.get("good_name"), "compliant")
            bad_name = validate_slug(payload.get("bad_name"), "violation")
        except ValueError as exc:
            self._send_error_json(HTTPStatus.BAD_REQUEST, str(exc))
            return

        result = run_grasp_test_fixtures(
            grasp_bin=self.server.grasp_bin,
            rule_id=rule_id,
            rule=rule,
            filename=filename,
            good_code=good_code,
            bad_code=bad_code,
            good_name=good_name,
            bad_name=bad_name,
        )
        status = HTTPStatus.OK if result.get("ok") else HTTPStatus.GATEWAY_TIMEOUT
        self._send_json(status, result)

    def _reject_method(self) -> None:
        if not self._validate_host():
            return
        self._send_error_json(
            HTTPStatus.METHOD_NOT_ALLOWED,
            "Method not allowed",
            extra_headers={"Allow": "GET, POST"},
        )

    do_PUT = _reject_method
    do_DELETE = _reject_method
    do_PATCH = _reject_method
    do_OPTIONS = _reject_method
    do_HEAD = _reject_method


def build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Run the local loopback grasp rule playground server."
    )
    parser.add_argument(
        "--host",
        default=DEFAULT_HOST,
        help=f"Loopback interface to bind (default: {DEFAULT_HOST}; non-loopback rejected)",
    )
    parser.add_argument(
        "--port",
        type=int,
        default=DEFAULT_PORT,
        help=f"TCP port to listen on (default: {DEFAULT_PORT}; use 0 for ephemeral)",
    )
    parser.add_argument(
        "--grasp",
        dest="grasp_path",
        default=None,
        help="Path to the grasp binary (default: PATH, then target/release/grasp)",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_arg_parser().parse_args(argv)
    if not is_loopback_host(args.host):
        sys.stderr.write(
            f"error: refusing to bind non-loopback address '{args.host}'; "
            "use 127.0.0.1, localhost, or ::1\n"
        )
        return 2

    try:
        grasp_bin = resolve_grasp_binary(args.grasp_path)
    except FileNotFoundError as exc:
        sys.stderr.write(f"error: {exc}\n")
        return 2

    try:
        server = PlaygroundHTTPServer((args.host.strip("[]"), args.port), grasp_bin)
    except (OSError, OverflowError) as exc:
        sys.stderr.write(f"error: cannot listen on {args.host} port {args.port}: {exc}\n")
        return 2
    bound_host, bound_port = server.server_address[:2]
    url_host = f"[{bound_host}]" if ":" in bound_host else bound_host
    print(f"grasp playground listening on http://{url_host}:{bound_port}/", flush=True)
    print(f"using grasp binary: {grasp_bin}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nshutting down playground server", flush=True)
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
