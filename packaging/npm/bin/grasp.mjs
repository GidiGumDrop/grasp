#!/usr/bin/env node
// Downloads and verifies the matching grasp release binary, caches it locally,
// and forwards all CLI arguments. Intended for zero-install trials via `npx @grasp-code/cli`.

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const REPO = "https://github.com/GidiGumDrop/grasp";
const TAG_RE = /^v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$/;
const SHA_RE = /^[0-9a-f]{64}$/;

const TARGETS = {
  "linux-x64": "x86_64-unknown-linux-gnu",
  "linux-arm64": "aarch64-unknown-linux-gnu",
  "darwin-arm64": "aarch64-apple-darwin",
  "darwin-x64": "x86_64-apple-darwin",
};

function packageVersion() {
  const pkgPath = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "package.json");
  const pkg = JSON.parse(fs.readFileSync(pkgPath, "utf8"));
  return pkg.version;
}

function resolveTag() {
  const raw = process.env.GRASP_VERSION || `v${packageVersion()}`;
  const tag = /^[0-9]/.test(raw) ? `v${raw}` : raw;
  if (!TAG_RE.test(tag)) {
    throw new Error(`Invalid grasp release tag: ${raw}`);
  }
  return tag;
}

function resolveTarget() {
  const key = `${process.platform}-${process.arch}`;
  const target = TARGETS[key];
  if (!target) {
    throw new Error(
      `There is no prebuilt grasp binary for ${process.platform} ${process.arch}. ` +
        `Try: cargo install --git ${REPO} grasp-core`,
    );
  }
  return target;
}

function cacheRoot() {
  if (process.env.GRASP_CLI_CACHE_DIR) {
    return process.env.GRASP_CLI_CACHE_DIR;
  }
  if (process.env.XDG_CACHE_HOME) {
    return path.join(process.env.XDG_CACHE_HOME, "grasp-cli");
  }
  return path.join(os.homedir(), ".cache", "grasp-cli");
}

async function fetchBuffer(url) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) {
    throw new Error(`Download failed (${res.status} ${res.statusText}) for ${url}`);
  }
  return Buffer.from(await res.arrayBuffer());
}

function expectedSha256(sumsText, fileName) {
  for (const line of sumsText.split(/\r?\n/)) {
    const parts = line.trim().split(/\s+/);
    if (parts.length < 2) {
      continue;
    }
    const digest = parts[0].toLowerCase();
    const candidate = parts[1].replace(/^\*/, "");
    if (candidate === fileName) {
      if (!SHA_RE.test(digest)) {
        throw new Error(`Invalid SHA-256 digest in SHA256SUMS.txt for ${fileName}`);
      }
      return digest;
    }
  }
  throw new Error(`Checksum for ${fileName} not found in SHA256SUMS.txt`);
}

async function ensureBinary(tag, target) {
  const name = `grasp-${tag}-${target}`;
  const dir = path.join(cacheRoot(), name);
  const binPath = path.join(dir, "grasp");
  if (fs.existsSync(binPath)) {
    return binPath;
  }

  const baseUrl = (
    process.env.GRASP_RELEASE_BASE_URL || `${REPO}/releases/download/${tag}`
  ).replace(/\/+$/, "");
  const archiveName = `${name}.tar.gz`;
  const [archiveBuf, sumsBuf] = await Promise.all([
    fetchBuffer(`${baseUrl}/${archiveName}`),
    fetchBuffer(`${baseUrl}/SHA256SUMS.txt`),
  ]);

  const want = expectedSha256(sumsBuf.toString("utf8"), archiveName);
  const have = createHash("sha256").update(archiveBuf).digest("hex");
  if (have !== want) {
    throw new Error(
      `Checksum mismatch for ${archiveName}: expected ${want}, got ${have}. Nothing was installed.`,
    );
  }

  fs.mkdirSync(cacheRoot(), { recursive: true });
  const stage = fs.mkdtempSync(path.join(cacheRoot(), ".grasp-stage-"));
  try {
    const archivePath = path.join(stage, archiveName);
    fs.writeFileSync(archivePath, archiveBuf);
    execFileSync("tar", ["-xzf", archivePath, "-C", stage, `${name}/grasp`], {
      stdio: "pipe",
    });
    const extracted = path.join(stage, name, "grasp");
    fs.chmodSync(extracted, 0o755);
    fs.mkdirSync(dir, { recursive: true });
    try {
      fs.renameSync(extracted, binPath);
    } catch (err) {
      if (!fs.existsSync(binPath)) {
        throw err;
      }
    }
  } finally {
    fs.rmSync(stage, { recursive: true, force: true });
  }
  return binPath;
}

async function main() {
  const tag = resolveTag();
  const target = resolveTarget();
  const binPath = await ensureBinary(tag, target);
  const child = spawn(binPath, process.argv.slice(2), { stdio: "inherit" });
  const forward = (sig) => {
    if (!child.killed) {
      child.kill(sig);
    }
  };
  for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.on(sig, forward);
  }
  await new Promise((resolve, reject) => {
    child.on("error", reject);
    child.on("exit", (code, signal) => {
      for (const sig of ["SIGINT", "SIGTERM", "SIGHUP"]) {
        process.off(sig, forward);
      }
      if (signal) {
        process.kill(process.pid, signal);
        resolve();
        return;
      }
      process.exitCode = code ?? 1;
      resolve();
    });
  });
}

main().catch((err) => {
  process.stderr.write(`grasp: ${err instanceof Error ? err.message : String(err)}\n`);
  process.exit(1);
});
