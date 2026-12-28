/** Fenced blocks, then inline code: what is in them is not a formula. */
const CODE =
  /^[ \t>]*(`{3,}|~{3,})[^\n]*(?:\n[\s\S]*?)?(?:\n[ \t>]*\1[`~]*[ \t]*(?=\n|$(?![\s\S]))|$(?![\s\S]))|(`+)(?!`)[\s\S]*?(?<!`)\2(?!`)/gm;

/** A formula alone on its lines, `\[ … \]` or `$$ … $$`: shown as a block. */
const BLOCK = /^([ \t>]*)(?:\\\[([\s\S]+?)\\\]|\$\$([^\n$]+)\$\$)[ \t]*$/gm;
const INLINE_BRACKETS = /\\\[([^\n]+?)\\\]|\\\(([\s\S]+?)\\\)/g;
/**
 * `$x$` with the rules of Pandoc, so that prices stay prices: no space inside
 * the dollars, and nothing glued to them outside.
 */
const DOLLARS = /(?<![\\\w$])\$(?![\s$])((?:\\.|[^\\$\n])+?)(?<!\s)\$(?![\w$])/g;

function rewrite(text: string): string {
  return text
    .replace(BLOCK, (_, indent: string, brackets?: string, dollars?: string) => {
      const lines = (brackets ?? dollars ?? "").trim().split(/\n[ \t>]*/);
      return ["$$", ...lines, "$$"].map((line) => indent + line).join("\n");
    })
    .replace(
      INLINE_BRACKETS,
      (_, wide?: string, tight?: string) => `$$${(wide ?? tight)!.trim()}$$`,
    )
    .replace(DOLLARS, (_, formula: string) => `$$${formula}$$`);
}

/**
 * The ways models write formulas, brought to the only one the Markdown parser
 * is set to read: two dollars, on their own lines for a block.
 */
export function normalizeMath(text: string): string {
  if (!/\$|\\[[(]/.test(text)) return text;
  let out = "";
  let cursor = 0;
  for (const code of text.matchAll(CODE)) {
    out += rewrite(text.slice(cursor, code.index)) + code[0];
    cursor = code.index + code[0].length;
  }
  return out + rewrite(text.slice(cursor));
}
