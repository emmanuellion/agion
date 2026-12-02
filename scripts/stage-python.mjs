#!/usr/bin/env node
import { cpSync, existsSync, mkdirSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { spawnSync } from "node:child_process";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const platform =
  process.argv[2] ??
  (process.platform === "darwin" ? "macos" : process.platform === "win32" ? "windows" : "linux");
const source = join(root, "vendor", "python", platform, "python");
const target = join(root, "src-tauri", "resources", "python");

if (!existsSync(source)) {
  console.log(`Runtime Python ${platform} absent, téléchargement…`);
  const fetched = spawnSync(join(root, "scripts", "fetch-python-runtime.sh"), [platform], {
    stdio: "inherit",
  });
  if (fetched.status !== 0) {
    console.error(`Impossible de préparer le runtime Python ${platform}.`);
    process.exit(fetched.status ?? 1);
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
