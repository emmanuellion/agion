#!/usr/bin/env node
// `npm run app:build` on every OS: stage Python, build Tauri, then re-sign and
// repack the DMG on macOS only. A Mac also builds its llama-server and its
// dictation engine when missing.
// Extra arguments are passed to `tauri build`.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";

// No shell: arguments reach the program as they are, on every OS.
function run(command, args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.status !== 0) process.exit(result.status ?? 1);
}

// The CLI's own entry point, run with node: no tauri.cmd shim to resolve.
const tauri = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");

if (process.platform === "darwin") {
  const target = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
  if (!existsSync(`src-tauri/binaries/llama-server-${target}`)) {
    run("bash", ["scripts/build-llama.sh"]);
  }
  if (!existsSync(`src-tauri/binaries/whisper-worker-${target}`)) {
    run("bash", ["scripts/build-whisper.sh"]);
  }
}
run(process.execPath, ["scripts/stage-python.mjs"]);
// The files of the automatic update need the signing key: a build without it
// makes the installers only.
const bundle = {};
if (process.env.TAURI_SIGNING_PRIVATE_KEY) bundle.createUpdaterArtifacts = true;
// Any tool that signs a Windows program, « %1 » standing for the file.
const signCommand = process.env.WINDOWS_SIGN_COMMAND;
if (signCommand && process.platform === "win32") bundle.windows = { signCommand };
const config = Object.keys(bundle).length > 0 ? ["--config", JSON.stringify({ bundle })] : [];
run(process.execPath, [tauri, "build", ...config, ...process.argv.slice(2)]);
if (process.platform === "darwin") run("sh", ["scripts/finalize-macos.sh"]);
