#!/usr/bin/env node
// `npm run app:build` on every OS: stage Python, build Tauri, then re-sign and
// repack the DMG on macOS only. Extra arguments are passed to `tauri build`.
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";

// No shell: arguments reach the program as they are, on every OS.
function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.status !== 0) process.exit(result.status ?? 1);
}

// The CLI's own entry point, run with node: no tauri.cmd shim to resolve.
const tauri = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");

run(process.execPath, ["scripts/stage-python.mjs"]);
run(process.execPath, [tauri, "build", ...process.argv.slice(2)]);
if (process.platform === "darwin") run("sh", ["scripts/finalize-macos.sh"]);
