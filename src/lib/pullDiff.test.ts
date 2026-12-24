import { expect, test } from "vitest";
import { readDiff } from "./pullDiff";

test("each line of a diff has its number, in the file it belongs to", () => {
  const diff = [
    "diff --git a/src/a b.ts b/src/a b.ts",
    "index 1..2 100644",
    "--- a/src/a b.ts",
    "+++ b/src/a b.ts",
    "@@ -3,3 +3,3 @@ function x() {",
    " same",
    // It looks like the header of a file, but it is a removed line.
    "--- old",
    "+new",
    " end",
    "\\ No newline at end of file",
    "diff --git a/img.png b/img.png",
    "Binary files a/img.png and b/img.png differ",
    "diff --git a/one b/one",
    "@@ -1 +1,2 @@",
    " x",
    "+y",
    "",
  ].join("\n");
  expect(readDiff(diff)).toEqual([
    {
      path: "src/a b.ts",
      added: 1,
      removed: 1,
      lines: [
        { sign: "@", line: 3, text: "function x() {" },
        { sign: " ", line: 3, text: "same" },
        { sign: "-", line: 4, text: "-- old" },
        { sign: "+", line: 4, text: "new" },
        { sign: " ", line: 5, text: "end" },
      ],
    },
    { path: "img.png", added: 0, removed: 0, lines: [] },
    {
      path: "one",
      added: 1,
      removed: 0,
      lines: [
        { sign: "@", line: 1, text: "" },
        { sign: " ", line: 1, text: "x" },
        { sign: "+", line: 2, text: "y" },
      ],
    },
  ]);
});
