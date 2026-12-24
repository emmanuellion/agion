import hljs from "highlight.js/lib/common";
import dockerfile from "highlight.js/lib/languages/dockerfile";
import dos from "highlight.js/lib/languages/dos";
import powershell from "highlight.js/lib/languages/powershell";

hljs.registerLanguage("dockerfile", dockerfile);
hljs.registerLanguage("dos", dos);
hljs.registerLanguage("powershell", powershell);

/** Extensions the library does not know by themselves. */
const ALSO: Record<string, string> = {
  mts: "typescript",
  cts: "typescript",
  vue: "xml",
  svelte: "xml",
  jsonc: "json",
};

/** Language of a file by its name, null for plain text. */
export function languageOf(path: string): string | null {
  const name = (path.split(/[\\/]/).pop() ?? "").toLowerCase();
  if (/^(dockerfile|makefile)$/.test(name)) return name;
  const extension = /\.([^.]+)$/.exec(name)?.[1];
  if (!extension) return null;
  const language = ALSO[extension] ?? extension;
  return hljs.getLanguage(language) ? language : null;
}

export const linesOf = (text: string) => text.replace(/\r\n?/g, "\n").split("\n");

/** Each line coloured as HTML, safe to insert: the library escapes the text. */
export function highlightLines(lines: string[], language: string | null): string[] {
  const { value } = hljs.highlight(lines.join("\n"), {
    language: language ?? "plaintext",
    ignoreIllegals: true,
  });
  // A comment or a string can span lines: its colour is closed and opened again at each.
  const open: string[] = [];
  return value.split("\n").map((line) => {
    const start = open.join("");
    for (const [tag] of line.matchAll(/<span[^>]*>|<\/span>/g)) {
      if (tag === "</span>") open.pop();
      else open.push(tag);
    }
    return start + line + "</span>".repeat(open.length);
  });
}

/** One line shown: `at` is its place in the new text, or in the old one when removed. */
export interface Row {
  sign: " " | "+" | "-";
  at: number;
}

/** Compares two texts line by line, in the order to show them. */
export function diffLines(before: string[], after: string[]): Row[] {
  let start = 0;
  while (start < before.length && start < after.length && before[start] === after[start]) start++;
  let end = 0;
  const most = Math.min(before.length, after.length) - start;
  while (end < most && before[before.length - 1 - end] === after[after.length - 1 - end]) end++;

  const old = before.slice(start, before.length - end);
  const now = after.slice(start, after.length - end);
  const rows: Row[] = after.slice(0, start).map((_, at) => ({ sign: " ", at }));
  const width = now.length + 1;
  // shortcut: past this size the changed part shows as replaced whole; use Myers if it matters.
  const comparable = old.length * now.length <= 4_000_000;
  // Longest common part of what is left, from each pair of lines.
  const common = new Uint32Array(comparable ? (old.length + 1) * width : 0);
  if (comparable) {
    for (let i = old.length - 1; i >= 0; i--) {
      for (let j = now.length - 1; j >= 0; j--) {
        common[i * width + j] =
          old[i] === now[j]
            ? common[(i + 1) * width + j + 1] + 1
            : Math.max(common[(i + 1) * width + j], common[i * width + j + 1]);
      }
    }
  }
  let i = 0;
  let j = 0;
  while (i < old.length || j < now.length) {
    if (comparable && i < old.length && j < now.length && old[i] === now[j]) {
      rows.push({ sign: " ", at: start + j++ });
      i++;
    } else if (
      i < old.length &&
      (j === now.length || !comparable || common[(i + 1) * width + j] >= common[i * width + j + 1])
    ) {
      rows.push({ sign: "-", at: start + i++ });
    } else {
      rows.push({ sign: "+", at: start + j++ });
    }
  }
  for (let at = after.length - end; at < after.length; at++) rows.push({ sign: " ", at });
  return rows;
}
