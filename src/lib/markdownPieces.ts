/** A line that starts a paragraph or a heading for sure, and so closes every list and quote. */
const STARTS = /^(?:\p{L}|\*\*\p{L}|#{1,6} )/u;
/** What opens a block that may hold empty lines: code, or a formula once normalised. */
const OPENS = /^( {0,3})(?:(`{3,})[^`]*|(~{3,}).*|(\${2,})[^$]*)$/;
/** The same deeper in a list or a quote: where it ends depends on what holds it. */
const HIDDEN = /^(?:[ \t>]|[-+*][ \t]|\d+[.)][ \t])*(?:`{3}|~{3}|\${2}[^$]*$)/;
/** Not `trim`: a no-break space is text to Markdown. */
const BLANK = /^[ \t]*$/;
/** HTML follows rules of its own about empty lines. */
const HTML = /^ {0,3}<[a-z!?/]/im;

/**
 * Cuts Markdown into pieces that read the same alone as in the whole, so the ones
 * already written need not be read again while the last one grows. Only sure places
 * are cut; where there is a doubt, the piece is longer.
 */
export function markdownPieces(text: string): string[] {
  // A definition (`[a]: url`, `[^1]: note`) acts on the whole text.
  if (text.includes("]:") || text.includes("\r") || HTML.test(text)) return [text];
  const pieces: string[] = [];
  let open: { mark: string; inset: string } | null = null;
  let from = 0;
  let filled = false;
  let blank = false;
  for (let at = 0; at < text.length;) {
    const newline = text.indexOf("\n", at);
    const end = newline === -1 ? text.length : newline;
    const line = text.slice(at, end);
    if (BLANK.test(line)) {
      blank = true;
    } else {
      if (open) {
        const rest: string = line.replace(/^[ \t]+|[ \t]+$/g, "");
        const closes: boolean =
          rest.length >= open.mark.length && rest === open.mark[0].repeat(rest.length);
        // Set in, it may belong to a list or not, which only the same margin settles.
        if (open.inset && (closes ? line.search(/\S/) !== open.inset.length : !/^\s/.test(line)))
          break;
        if (closes && /^ {0,3}\S/.test(line)) open = null;
      } else {
        if (blank && filled && STARTS.test(line)) {
          pieces.push(text.slice(from, at));
          from = at;
        }
        const opens = OPENS.exec(line);
        if (!opens && HIDDEN.test(line)) break;
        if (opens) open = { mark: opens[2] ?? opens[3] ?? opens[4], inset: opens[1] };
      }
      blank = false;
      filled = true;
    }
    at = end + 1;
  }
  return [...pieces, text.slice(from)];
}
