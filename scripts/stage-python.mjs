#!/usr/bin/env node
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const platform =
  process.argv[2] ??
  (process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux");
const source = join(root, "vendor", "python", platform, "python");
const target = join(root, "src-tauri", "resources", "python");
const fetchScript = join(root, "scripts", "fetch-python-runtime.sh");

function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.status !== 0) {
    console.error(`Échec : ${command} ${args.join(" ")}`);
    process.exit(result.status ?? 1);
  }
}

// On a Windows host there is no reliable POSIX shell (bash may be WSL), so the
// Windows runtime is fetched with the system curl.exe/tar.exe and its own pip.
// Version and tag come from fetch-python-runtime.sh to keep a single source.
function fetchWindowsNative() {
  const script = readFileSync(fetchScript, "utf8");
  const tag = script.match(/^TAG="([^"]+)"/m)[1];
  const version = script.match(/^VERSION="([^"]+)"/m)[1];
  const packages = script
    .match(/--only-binary=:all: \\\s*\n\s*(.+)/)[1]
    .trim()
    .split(/\s+/)
    .map((p) => p.replace(/'/g, ""));
  const archive = `cpython-${version}+${tag}-x86_64-pc-windows-msvc-install_only.tar.gz`;
  const url = `https://github.com/astral-sh/python-build-standalone/releases/download/${tag}/${archive.replace("+", "%2B")}`;
  const tmp = mkdtempSync(join(tmpdir(), "agion-python-"));
  const dest = dirname(source);
  // Explicit System32 paths: a GNU tar from Git/MSYS on PATH reads "C:" as a remote host.
  const system32 = join(process.env.SystemRoot ?? "C:\\Windows", "System32");
  try {
    mkdirSync(dest, { recursive: true });
    console.log(`==> Python ${version} Windows (${archive})`);
    run(join(system32, "curl.exe"), [
      "-fL",
      "--retry",
      "3",
      "-o",
      join(tmp, "windows.tar.gz"),
      url,
    ]);
    run(join(system32, "tar.exe"), ["-xzf", join(tmp, "windows.tar.gz"), "-C", dest]);
    console.log("==> Bibliothèques Windows");
    run(join(source, "python.exe"), [
      "-m",
      "pip",
      "install",
      "--no-cache-dir",
      "--disable-pip-version-check",
      ...packages,
    ]);
    writeFileSync(join(source, "AGION_PYTHON_READY"), "");
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
}

if (!existsSync(join(source, "AGION_PYTHON_READY"))) {
  console.log(`Runtime Python ${platform} absent, téléchargement…`);
  if (process.platform === "win32" && platform === "windows") {
    fetchWindowsNative();
  } else {
    run(fetchScript, [platform]);
  }
}

if (!existsSync(join(source, "AGION_PYTHON_READY"))) {
  console.error(`Le runtime ${source} n'est pas marqué prêt (AGION_PYTHON_READY).`);
  process.exit(1);
}

rmSync(target, { recursive: true, force: true });
mkdirSync(dirname(target), { recursive: true });
cpSync(source, target, { recursive: true, verbatimSymlinks: true });
console.log(`Runtime Python ${platform} copié dans src-tauri/resources/python`);
