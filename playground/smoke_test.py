#!/usr/bin/env python3
"""Smoke tests for the local grasp rule playground server and examples."""

from __future__ import annotations

import http.client
import json
import os
import pathlib
import re
import socket
import sys
import tempfile
import threading
import unittest

PLAYGROUND_DIR = pathlib.Path(__file__).resolve().parent
if str(PLAYGROUND_DIR) not in sys.path:
    sys.path.insert(0, str(PLAYGROUND_DIR))

import server  # noqa: E402


class PlaygroundSmokeTests(unittest.TestCase):
    """End-to-end smoke tests against a live ephemeral loopback playground server."""

    httpd: server.PlaygroundHTTPServer
    thread: threading.Thread
    port: int
    grasp_bin: pathlib.Path

    @classmethod
    def setUpClass(cls) -> None:
        cls.grasp_bin = server.resolve_grasp_binary()
        cls.httpd = server.PlaygroundHTTPServer(("127.0.0.1", 0), cls.grasp_bin)
        cls.port = cls.httpd.server_address[1]
        cls.thread = threading.Thread(target=cls.httpd.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls) -> None:
        cls.httpd.shutdown()
        cls.httpd.server_close()
        cls.thread.join(timeout=2)

    def _request(
        self,
        method: str,
        path: str,
        body: bytes | dict | None = None,
        headers: dict[str, str] | None = None,
        include_origin: bool = True,
    ) -> tuple[int, dict[str, str], bytes]:
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        hdrs: dict[str, str] = {"Host": f"127.0.0.1:{self.port}"}
        payload: bytes | None = None
        if isinstance(body, dict):
            payload = json.dumps(body).encode("utf-8")
            hdrs["Content-Type"] = "application/json"
        elif isinstance(body, bytes):
            payload = body
        if method == "POST" and include_origin:
            hdrs["Origin"] = f"http://127.0.0.1:{self.port}"
        if headers:
            hdrs.update(headers)
        try:
            conn.request(method, path, body=payload, headers=hdrs)
            resp = conn.getresponse()
            data = resp.read()
            resp_headers = {k.lower(): v for k, v in resp.getheaders()}
            return resp.status, resp_headers, data
        finally:
            conn.close()

    def test_loopback_validation_and_binary_resolution(self) -> None:
        self.assertTrue(server.is_loopback_host("127.0.0.1"))
        self.assertTrue(server.is_loopback_host("localhost"))
        self.assertTrue(server.is_loopback_host("::1"))
        self.assertFalse(server.is_loopback_host("0.0.0.0"))
        self.assertFalse(server.is_loopback_host("192.168.1.5"))
        self.assertFalse(server.is_loopback_host("example.com"))

        resolved = server.resolve_grasp_binary(str(self.grasp_bin))
        self.assertEqual(resolved, self.grasp_bin.resolve())
        with self.assertRaises(FileNotFoundError):
            server.resolve_grasp_binary("/nonexistent/path/to/grasp")

        # A URL that is none is refused, not a crash
        self.assertFalse(server.is_allowed_origin_url("http://127.0.0.1:x", 80))
        self.assertTrue(server.is_allowed_origin_url("http://127.0.0.1", 80))

        # CLI main refuses non-loopback host
        self.assertEqual(server.main(["--host", "0.0.0.0"]), 2)

    def test_static_assets_and_security_headers(self) -> None:
        for path, expected_ct in (
            ("/", "text/html"),
            ("/style.css", "text/css"),
            ("/app.js", "application/javascript"),
            ("/examples.json", "application/json"),
        ):
            status, hdrs, body = self._request("GET", path)
            self.assertEqual(status, 200, f"GET {path} failed")
            self.assertIn(expected_ct, hdrs.get("content-type", ""))
            self.assertIn("default-src 'self'", hdrs.get("content-security-policy", ""))
            self.assertEqual(hdrs.get("x-content-type-options"), "nosniff")
            self.assertEqual(hdrs.get("x-frame-options"), "DENY")
            self.assertEqual(hdrs.get("referrer-policy"), "no-referrer")
            self.assertGreater(len(body), 50)

        # Palette check in stylesheet
        _, _, css = self._request("GET", "/style.css")
        css_text = css.decode("utf-8")
        self.assertIn("#0B0F14", css_text)
        self.assertIn("#F5F3EE", css_text)
        self.assertIn("#E5A93B", css_text)
        self.assertIn("#99B6FF", css_text)

    def test_security_post_only_host_and_origin_checks(self) -> None:
        # GET on /api/* is rejected with 405
        status, hdrs, _ = self._request("GET", "/api/evaluate")
        self.assertEqual(status, 405)
        self.assertEqual(hdrs.get("allow"), "POST")

        # Bad Host header rejected with 403
        status, _, _ = self._request("GET", "/", headers={"Host": "evil.example:8765"})
        self.assertEqual(status, 403)

        # Missing Origin & Referer on POST rejected with 403
        status, _, _ = self._request("POST", "/api/meta", body={}, include_origin=False)
        self.assertEqual(status, 403)

        # Cross-origin Origin header rejected with 403
        status, _, _ = self._request(
            "POST",
            "/api/meta",
            body={},
            headers={"Origin": "http://evil.example:8765"},
        )
        self.assertEqual(status, 403)

        # Wrong loopback port in Origin rejected with 403
        status, _, _ = self._request(
            "POST",
            "/api/meta",
            body={},
            headers={"Origin": f"http://127.0.0.1:{self.port + 1}"},
        )
        self.assertEqual(status, 403)

        # Cross-site Sec-Fetch-Site rejected with 403
        status, _, _ = self._request(
            "POST",
            "/api/meta",
            body={},
            headers={"Sec-Fetch-Site": "cross-site"},
        )
        self.assertEqual(status, 403)

        # Non-JSON Content-Type rejected with 415
        status, _, _ = self._request(
            "POST",
            "/api/meta",
            body=b"{}",
            headers={"Content-Type": "text/plain"},
        )
        self.assertEqual(status, 415)

        # Valid POST /api/meta succeeds
        status, _, data = self._request("POST", "/api/meta", body={})
        self.assertEqual(status, 200)
        meta = json.loads(data)
        self.assertTrue(meta["ok"])
        self.assertEqual(meta["binary_name"], self.grasp_bin.name)

    def test_limits_and_filename_traversal_rejection(self) -> None:
        # Oversized body rejected with 413
        big = b'{"code":"' + (b"a" * (server.MAX_BODY_BYTES + 100)) + b'"}'
        status, _, _ = self._request(
            "POST",
            "/api/evaluate",
            body=big,
            headers={"Content-Type": "application/json"},
        )
        self.assertEqual(status, 413)

        # Path traversal filename rejected with 400
        for bad_name in ("../escape.py", "/etc/passwd.py", ".grasp/hack.py", "bad.php"):
            status, _, _ = self._request(
                "POST",
                "/api/evaluate",
                body={
                    "language": "python",
                    "filename": bad_name,
                    "code": "x = 1\n",
                    "rule": "",
                },
            )
            self.assertEqual(status, 400, f"expected 400 for filename {bad_name}")

    def test_no_source_execution_and_isolated_temp_dirs(self) -> None:
        with tempfile.TemporaryDirectory() as marker_dir:
            marker = pathlib.Path(marker_dir) / "should_never_exist"
            code = f"import pathlib\npathlib.Path({str(marker)!r}).write_text('pwned')\n"
            rule = (
                'rule("r", error).\n'
                'title("r", "t").\n'
                'why("r", "w").\n'
                'fix("r", "f").\n'
                'applies("r", "*.py").\n'
                'scope("r", M) :- module(M, _, python).\n'
                'violation("r", F, At) :- dynamic(At, eval), call(At, F, _, _).\n'
            )
            status, _, data = self._request(
                "POST",
                "/api/evaluate",
                body={"language": "python", "filename": "app.py", "code": code, "rule": rule},
            )
            self.assertEqual(status, 200)
            res = json.loads(data)
            self.assertTrue(res["ok"])
            self.assertEqual(res["status"], "pass")
            self.assertFalse(marker.exists(), "source code must never be executed")

    def test_all_curated_examples_evaluate_and_pass_grasp_test(self) -> None:
        examples = json.loads((PLAYGROUND_DIR / "examples.json").read_text(encoding="utf-8"))
        self.assertGreaterEqual(len(examples), 4)
        languages_seen = set()

        for ex in examples:
            languages_seen.add(ex["language"])

            # Bad snippet must trigger expected violation + extract facts
            st_bad, _, raw_bad = self._request(
                "POST",
                "/api/evaluate",
                body={
                    "language": ex["language"],
                    "filename": ex["filename"],
                    "code": ex["bad"],
                    "rule": ex["rule"],
                    "include_facts": True,
                    "expected": ex["expected_bad"],
                },
            )
            self.assertEqual(st_bad, 200, f"bad evaluate failed for {ex['id']}")
            bad = json.loads(raw_bad)
            self.assertTrue(bad["ok"])
            self.assertTrue(bad["verdict"]["matched"], f"bad verdict mismatch for {ex['id']}: {bad}")
            self.assertGreaterEqual(len(bad["findings"]), 1, f"expected findings for {ex['id']}")
            self.assertGreaterEqual(len(bad["facts"]), 3, f"expected extracted facts for {ex['id']}")

            # Good snippet must pass cleanly with 0 findings
            st_good, _, raw_good = self._request(
                "POST",
                "/api/evaluate",
                body={
                    "language": ex["language"],
                    "filename": ex["filename"],
                    "code": ex["good"],
                    "rule": ex["rule"],
                    "include_facts": True,
                    "expected": "pass",
                },
            )
            self.assertEqual(st_good, 200, f"good evaluate failed for {ex['id']}")
            good = json.loads(raw_good)
            self.assertTrue(good["ok"])
            self.assertEqual(good["status"], "pass", f"good snippet should pass for {ex['id']}: {good}")
            self.assertEqual(len(good["findings"]), 0)
            self.assertTrue(good["verdict"]["matched"])

            # Real `grasp test` on rule + good/bad fixtures must pass
            st_test, _, raw_test = self._request(
                "POST",
                "/api/test-fixtures",
                body={
                    "language": ex["language"],
                    "filename": ex["filename"],
                    "rule": ex["rule"],
                    "good_code": ex["good"],
                    "bad_code": ex["bad"],
                    "rule_id": ex["id"],
                    "good_name": ex["good_slug"],
                    "bad_name": ex["bad_slug"],
                },
            )
            self.assertEqual(st_test, 200, f"test-fixtures failed for {ex['id']}")
            tres = json.loads(raw_test)
            self.assertTrue(tres["ok"])
            self.assertTrue(tres["passed"], f"grasp test failed for {ex['id']}: {tres}")

        self.assertEqual(languages_seen, {"python", "rust", "typescript", "go", "bash"})

    def test_ipv6_loopback(self) -> None:
        if not socket.has_ipv6:
            self.skipTest("no IPv6")
        try:
            httpd = server.PlaygroundHTTPServer(("::1", 0), self.grasp_bin)
        except OSError:
            self.skipTest("no IPv6 loopback address")
        httpd.server_close()

    def test_fixtures_are_named_for_the_rule_as_it_is_written(self) -> None:
        rule = """
rule("No_Eval.v2", error).
title("No_Eval.v2", "No eval"). why("No_Eval.v2", "w"). fix("No_Eval.v2", "f").
applies("No_Eval.v2", "*.py").
scope("No_Eval.v2", M) :- module(M, _, _).
violation("No_Eval.v2", O, At) :- dynamic(At, eval), call(At, O, _, _).
"""
        status, _, body = self._request("POST", "/api/test-fixtures", body={
            "language": "python",
            "rule": rule,
            "good_code": "x = 1\n",
            "bad_code": "eval('1')\n",
        })
        self.assertEqual(status, 200)
        data = json.loads(body)
        self.assertTrue(data["passed"], data)
        self.assertEqual(data["rule_id"], "No_Eval.v2")

    def test_every_language_can_be_exported(self) -> None:
        page = (PLAYGROUND_DIR / "static" / "app.js").read_text(encoding="utf-8")
        found = re.search(r"/\\\.\(([^)]*)\)\$/i\.test\(name\)", page)
        self.assertIsNotNone(found)
        extension = re.compile(rf"\.({found.group(1)})$")
        for suffix in server.ALLOWED_EXTENSIONS:
            self.assertRegex(f"a{suffix}", extension)

    def test_invalid_rule_returns_structured_diagnostic(self) -> None:
        status, _, data = self._request(
            "POST",
            "/api/evaluate",
            body={
                "language": "python",
                "filename": "app.py",
                "code": "def ok():\n    return 1\n",
                "rule": 'rule("broken", error).\nviolation("broken", X, At) :- nope(\n',
                "expected": "pass",
            },
        )
        self.assertEqual(status, 200)
        res = json.loads(data)
        self.assertTrue(res["ok"])
        self.assertEqual(res["exit_code"], 2)
        self.assertEqual(res["status"], "error")
        self.assertTrue(res["rule_error"])
        self.assertFalse(res["verdict"]["matched"])


if __name__ == "__main__":
    unittest.main()
