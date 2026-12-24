/** A line of a pull request; `line` counts from 1, in the old file when removed. */
export interface DiffLine {
  sign: "+" | "-" | " " | "@";
  line: number;
  text: string;
}

export interface DiffFile {
  path: string;
  added: number;
  removed: number;
  lines: DiffLine[];
}

/** The files of a unified diff, as `gh pr diff` gives it. */
export function readDiff(diff: string): DiffFile[] {
  const files: DiffFile[] = [];
  let old = 0;
  let now = 0;
  // Lines the hunk still has: a removed line can look like a header, « --- a ».
  let [oldLeft, nowLeft] = [0, 0];
  for (const raw of diff.split("\n")) {
    const file = files[files.length - 1];
    if (file && (oldLeft > 0 || nowLeft > 0)) {
      const sign = raw[0];
      const text = raw.slice(1).replace(/\r$/, "");
      if (sign === "+") {
        file.lines.push({ sign, line: now++, text });
        file.added++;
        nowLeft--;
        continue;
      }
      if (sign === "-") {
        file.lines.push({ sign, line: old++, text });
        file.removed++;
        oldLeft--;
        continue;
      }
      if (sign === " ") {
        file.lines.push({ sign, line: now++, text });
        old++;
        oldLeft--;
        nowLeft--;
        continue;
      }
      if (sign === "\\") continue;
    }
    const start = /^diff --git .* "?b\/(.*?)"?$/.exec(raw);
    if (start) {
      files.push({ path: start[1], added: 0, removed: 0, lines: [] });
      [oldLeft, nowLeft] = [0, 0];
      continue;
    }
    const hunk = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)$/.exec(raw);
    if (!file || !hunk) continue;
    old = Number(hunk[1]);
    now = Number(hunk[3]);
    oldLeft = Number(hunk[2] ?? 1);
    nowLeft = Number(hunk[4] ?? 1);
    file.lines.push({ sign: "@", line: now, text: hunk[5].trim() });
  }
  return files;
}
