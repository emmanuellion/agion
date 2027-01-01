import type { ReactNode } from "react";
import { Check, Copy, TriangleAlert } from "lucide-react";
import { cn } from "../../lib/format";
import { useCopy } from "../../hooks/useCopy";

/** Holds a block to take elsewhere: one click copies all of `text`. */
export function CopyBox({ text, children }: { text: string; children: ReactNode }) {
  const { copied, failed, copy } = useCopy(text);
  const outcome = copied ? "Copié" : failed ? "Copie impossible" : null;
  const label = outcome ?? "Tout copier";
  return (
    <div className="code-box">
      {children}
      {text && (
        <button
          type="button"
          className={cn("icon-button code-box__copy", copied && "is-copied", failed && "is-failed")}
          title={label}
          aria-label={label}
          onClick={() => void copy()}
        >
          {copied ? (
            <Check size={15} aria-hidden />
          ) : failed ? (
            <TriangleAlert size={15} aria-hidden />
          ) : (
            <Copy size={15} aria-hidden />
          )}
          {outcome}
        </button>
      )}
    </div>
  );
}

/** A block of code or of text. */
export function CodeBlock({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <CopyBox text={text}>
      <pre className="code-block">{children ?? <code>{text}</code>}</pre>
    </CopyBox>
  );
}
