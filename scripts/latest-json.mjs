#!/usr/bin/env node
// Writes the file Agion reads to learn about a new version, from the .sig files
// of a release: node scripts/latest-json.mjs <folder> <tag> <owner/repo>
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

/** End of each installer's name, and the systems that update from it. */
const PLATFORMS = [
  // Without a suffix: an Agion that does not know how it was installed.
  ["-setup.exe", ["windows-x86_64-nsis", "windows-x86_64"]],
  [".msi", ["windows-x86_64-msi"]],
  ["_aarch64.app.tar.gz", ["darwin-aarch64"]],
  ["_x64.app.tar.gz", ["darwin-x86_64"]],
];

/** `signatures`: name of each .sig file, and what it holds. */
export function latest(signatures, tag, repo) {
  const version = tag.replace(/^v/, "");
  const platforms = {};
  for (const [name, signature] of Object.entries(signatures)) {
    const file = name.replace(/\.sig$/, "");
    // Agion would install it, find itself in the old version, and start again.
    if (!file.includes(`_${version}_`))
      throw new Error(
        `${file} n'est pas la version ${version} : corrige tauri.conf.json ou le tag`,
      );
    const targets = PLATFORMS.find(([end]) => file.endsWith(end))?.[1] ?? [];
    for (const target of targets)
      platforms[target] = {
        signature: signature.trim(),
        url: `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(file)}`,
      };
  }
  return { version, platforms };
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [folder, tag, repo] = process.argv.slice(2);
  const names = readdirSync(folder).filter((name) => name.endsWith(".sig"));
  const signatures = Object.fromEntries(
    names.map((name) => [name, readFileSync(join(folder, name), "utf8")]),
  );
  writeFileSync("latest.json", JSON.stringify(latest(signatures, tag, repo), null, 2));
}
