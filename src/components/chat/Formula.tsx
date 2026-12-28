import { useMemo } from "react";
import { renderToString } from "katex";
import "katex/dist/katex.min.css";

/** A LaTeX formula. One KaTeX cannot read, or not finished yet, stays as written. */
export default function Formula({ source, block }: { source: string; block: boolean }) {
  const html = useMemo(() => {
    try {
      // `trust` off: no link and no picture from inside a formula.
      return renderToString(source, { displayMode: block, trust: false, strict: "ignore" });
    } catch {
      return null;
    }
  }, [source, block]);
  if (html === null) return <code>{source}</code>;
  return (
    <span
      className={block ? "formula formula--block" : "formula"}
      dangerouslySetInnerHTML={{ __html: html }}
    />
  );
}
