#!/usr/bin/env python3
"""Render Formula/grasp.rb for GidiGumDrop/homebrew-tap from SHA256SUMS.txt."""

from __future__ import annotations

import argparse
from pathlib import Path
import re
import sys

TAG_RE = re.compile(r"^v([0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?)$")
SHA_RE = re.compile(r"^[0-9a-f]{64}$")

TARGETS = (
    ("macos_arm", "aarch64-apple-darwin"),
    ("macos_intel", "x86_64-apple-darwin"),
    ("linux_arm", "aarch64-unknown-linux-gnu"),
    ("linux_intel", "x86_64-unknown-linux-gnu"),
)


def parse_sums(text: str) -> dict[str, str]:
    sums: dict[str, str] = {}
    for line in text.splitlines():
        parts = line.strip().split()
        if len(parts) < 2:
            continue
        digest, name = parts[0].lower(), parts[1].lstrip("*")
        if not SHA_RE.match(digest):
            raise ValueError(f"invalid SHA-256 digest for {name}: {digest!r}")
        sums[name] = digest
    return sums


def render(tag: str, sums_text: str, repo: str = "https://github.com/GidiGumDrop/grasp") -> str:
    match = TAG_RE.match(tag)
    if not match:
        raise ValueError(f"invalid release tag {tag!r}: expected vMAJOR.MINOR.PATCH")
    version = match.group(1)
    sums = parse_sums(sums_text)
    urls: dict[str, tuple[str, str]] = {}
    for key, triple in TARGETS:
        archive = f"grasp-{tag}-{triple}.tar.gz"
        if archive not in sums:
            raise ValueError(f"missing checksum for {archive}")
        urls[key] = (f"{repo}/releases/download/{tag}/{archive}", sums[archive])

    return (
        "class Grasp < Formula\n"
        '  desc "Find repository conventions and enforce them as tested rules for coding agents and CI"\n'
        f'  homepage "{repo}"\n'
        f'  version "{version}"\n'
        '  license "Apache-2.0"\n'
        "\n"
        "  on_macos do\n"
        "    on_arm do\n"
        f'      url "{urls["macos_arm"][0]}"\n'
        f'      sha256 "{urls["macos_arm"][1]}"\n'
        "    end\n"
        "    on_intel do\n"
        f'      url "{urls["macos_intel"][0]}"\n'
        f'      sha256 "{urls["macos_intel"][1]}"\n'
        "    end\n"
        "  end\n"
        "\n"
        "  on_linux do\n"
        "    on_arm do\n"
        f'      url "{urls["linux_arm"][0]}"\n'
        f'      sha256 "{urls["linux_arm"][1]}"\n'
        "    end\n"
        "    on_intel do\n"
        f'      url "{urls["linux_intel"][0]}"\n'
        f'      sha256 "{urls["linux_intel"][1]}"\n'
        "    end\n"
        "  end\n"
        "\n"
        "  def install\n"
        '    bin.install "grasp"\n'
        "  end\n"
        "\n"
        "  test do\n"
        '    assert_match "grasp #{version}", shell_output("#{bin}/grasp --version")\n'
        "  end\n"
        "end\n"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True, help="Release tag, e.g. v0.8.1")
    parser.add_argument("--sums", required=True, type=Path, help="Path to SHA256SUMS.txt")
    parser.add_argument("--out", type=Path, help="Write formula to this path instead of stdout")
    args = parser.parse_args(argv)
    formula = render(args.tag, args.sums.read_text(encoding="utf-8"))
    if args.out is not None:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(formula, encoding="utf-8")
    else:
        sys.stdout.write(formula)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
