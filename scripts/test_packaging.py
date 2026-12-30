"""Offline tests for Homebrew formula rendering and the @grasp-code/cli npm wrapper."""

from __future__ import annotations

import functools
import hashlib
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile
import threading
import unittest

import scripts.render_homebrew_formula as homebrew


ROOT = Path(__file__).resolve().parents[1]
NPM_BIN = ROOT / "packaging/npm/bin/grasp.mjs"


def fake_sha(seed: str) -> str:
    return hashlib.sha256(seed.encode("utf-8")).hexdigest()


class HomebrewFormulaTests(unittest.TestCase):
    def test_renders_all_four_targets(self):
        tag = "v0.8.1"
        sums = "\n".join(
            f"{fake_sha(triple)}  grasp-{tag}-{triple}.tar.gz"
            for _, triple in homebrew.TARGETS
        )
        formula = homebrew.render(tag, sums)
        self.assertIn('class Grasp < Formula', formula)
        self.assertIn('version "0.8.1"', formula)
        self.assertIn('license "Apache-2.0"', formula)
        for _, triple in homebrew.TARGETS:
            self.assertIn(f"grasp-{tag}-{triple}.tar.gz", formula)
            self.assertIn(fake_sha(triple), formula)

    def test_rejects_missing_target_or_bad_tag(self):
        with self.assertRaises(ValueError):
            homebrew.render("0.8.1", "")
        with self.assertRaises(ValueError):
            homebrew.render("v0.8.1", f"{fake_sha('x')}  grasp-v0.8.1-x86_64-apple-darwin.tar.gz\n")


class NpmWrapperTests(unittest.TestCase):
    def _serve_release(self, directory: Path, tag: str, target: str, corrupt_sha: bool = False):
        name = f"grasp-{tag}-{target}"
        archive_path = directory / f"{name}.tar.gz"
        script = b"#!/bin/sh\necho \"stub-grasp $*\"\nexit 0\n"
        with tarfile.open(archive_path, "w:gz") as tar:
            info = tarfile.TarInfo(name=f"{name}/grasp")
            info.size = len(script)
            info.mode = 0o755
            tar.addfile(info, io.BytesIO(script))
        digest = hashlib.sha256(archive_path.read_bytes()).hexdigest()
        if corrupt_sha:
            digest = "0" * 64
        (directory / "SHA256SUMS.txt").write_text(f"{digest}  {archive_path.name}\n", encoding="utf-8")

        class QuietHandler(SimpleHTTPRequestHandler):
            def log_message(self, format, *args):
                pass
        quiet = functools.partial(QuietHandler, directory=str(directory))
        server = ThreadingHTTPServer(("127.0.0.1", 0), quiet)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.addCleanup(server.shutdown)
        self.addCleanup(server.server_close)
        return f"http://127.0.0.1:{server.server_port}"

    def _current_target(self) -> str | None:
        arch = os.uname().machine
        sysname = os.uname().sysname
        return {
            ("Linux", "x86_64"): "x86_64-unknown-linux-gnu",
            ("Linux", "aarch64"): "aarch64-unknown-linux-gnu",
            ("Darwin", "arm64"): "aarch64-apple-darwin",
            ("Darwin", "x86_64"): "x86_64-apple-darwin",
        }.get((sysname, arch))

    def test_npm_package_version_matches_cargo_toml(self):
        cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        match = re.search(r'^version = "([^"]+)"', cargo, re.M)
        self.assertIsNotNone(match)
        pkg = json.loads((ROOT / "packaging/npm/package.json").read_text(encoding="utf-8"))
        self.assertEqual(pkg["version"], match.group(1))
        self.assertEqual(pkg["bin"]["grasp"], "bin/grasp.mjs")

    def test_npm_wrapper_verifies_caches_and_forwards_args(self):
        if shutil.which("node") is None:
            self.skipTest("node not installed")
        target = self._current_target()
        if target is None:
            self.skipTest("unsupported host platform")

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            serve_dir = tmp_path / "release"
            serve_dir.mkdir()
            cache_dir = tmp_path / "cache"
            base_url = self._serve_release(serve_dir, "v0.8.1", target)
            env = {
                **os.environ,
                "GRASP_VERSION": "v0.8.1",
                "GRASP_RELEASE_BASE_URL": base_url,
                "GRASP_CLI_CACHE_DIR": str(cache_dir),
            }
            first = subprocess.run(
                ["node", str(NPM_BIN), "scan", "--commits", "0"],
                capture_output=True,
                text=True,
                env=env,
                timeout=30,
            )
            self.assertEqual(first.returncode, 0, first.stdout + first.stderr)
            self.assertEqual(first.stdout.strip(), "stub-grasp scan --commits 0")

            # Second run uses cache even if server URL is unreachable.
            env["GRASP_RELEASE_BASE_URL"] = "http://127.0.0.1:1"
            second = subprocess.run(
                ["node", str(NPM_BIN), "--version"],
                capture_output=True,
                text=True,
                env=env,
                timeout=30,
            )
            self.assertEqual(second.returncode, 0, second.stdout + second.stderr)
            self.assertEqual(second.stdout.strip(), "stub-grasp --version")

    def test_npm_wrapper_rejects_checksum_mismatch(self):
        if shutil.which("node") is None:
            self.skipTest("node not installed")
        target = self._current_target()
        if target is None:
            self.skipTest("unsupported host platform")

        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            serve_dir = tmp_path / "release"
            serve_dir.mkdir()
            cache_dir = tmp_path / "cache"
            base_url = self._serve_release(serve_dir, "v0.8.1", target, corrupt_sha=True)
            env = {
                **os.environ,
                "GRASP_VERSION": "v0.8.1",
                "GRASP_RELEASE_BASE_URL": base_url,
                "GRASP_CLI_CACHE_DIR": str(cache_dir),
            }
            res = subprocess.run(
                ["node", str(NPM_BIN), "--version"],
                capture_output=True,
                text=True,
                env=env,
                timeout=30,
            )
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("Checksum mismatch", res.stderr)
            self.assertFalse((cache_dir / f"grasp-v0.8.1-{target}" / "grasp").exists())


if __name__ == "__main__":
    unittest.main()
