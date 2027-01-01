import { plain } from "./format";

/** Where `needle` stands in the text drawn under `root`, whatever its accents and case. */
export function findRanges(root: Element, needle: string): Range[] {
  const wanted = plain(needle);
  if (!wanted) return [];
  // The words can be cut by bold or a link: the text is read as a whole, and each
  // of its letters remembers where it comes from.
  let text = "";
  const from: Array<[Text, number]> = [];
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, (node) =>
    node.parentElement?.closest("button, .turn__actions, .sr-only, [aria-hidden]")
      ? NodeFilter.FILTER_REJECT
      : NodeFilter.FILTER_ACCEPT,
  );
  let block: Element | null = null;
  while (walker.nextNode()) {
    const node = walker.currentNode as Text;
    const within =
      node.parentElement?.closest("p, li, td, th, pre, h1, h2, h3, h4, h5, h6") ?? null;
    if (text && within !== block) {
      text += "\n";
      from.push([node, 0]);
    }
    block = within;
    for (let at = 0; at < node.data.length; at++) {
      const letters = plain(node.data[at]);
      text += letters;
      for (let count = letters.length; count > 0; count--) from.push([node, at]);
    }
  }
  const ranges: Range[] = [];
  for (let at = text.indexOf(wanted); at !== -1; at = text.indexOf(wanted, at + wanted.length)) {
    const range = document.createRange();
    range.setStart(...from[at]);
    const [end, offset] = from[at + wanted.length - 1];
    range.setEnd(end, offset + 1);
    ranges.push(range);
  }
  return ranges;
}

const ALL = "agion-find";
const CURRENT = "agion-find-current";

/** Marks passages without touching the page. Nothing on a webview too old for it. */
export function highlight(ranges: Range[], current: Range | null) {
  if (typeof Highlight === "undefined" || !CSS.highlights) return;
  CSS.highlights.set(ALL, new Highlight(...ranges));
  CSS.highlights.set(CURRENT, new Highlight(...(current ? [current] : [])));
}
