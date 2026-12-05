#!/usr/bin/env node
// `npm run app:build` on every OS: stage Python, build Tauri, then re-sign and
// repack the DMG on macOS only. Extra arguments are passed to `tauri build`.
import { spawnSync } from "node:child_process";

function run(command, args) {
  // shell on Windows so npm's tauri.cmd shim resolves.
  const result = spawnSync(command, args, { stdio: "inherit", shell: process.platform === "win32" });
  if (result.status !== 0) process.exit(result.status ?? 1);
}

run("node", ["scripts/stage-python.mjs"]);
run("tauri", ["build", ...process.argv.slice(2)]);
if (process.platform === "darwin") run("sh", ["scripts/finalize-macos.sh"]);
