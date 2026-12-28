import type { ReactNode } from "react";
import { Check, Copy } from "lucide-react";
import { useCopy } from "../../hooks/useCopy";

/** A block of code or of text to take elsewhere: one click copies all of it. */
export function CodeBlock({ text, children }: { text: string; children?: ReactNode }) {
  const { copied, copy } = useCopy(text);
  const label = copied ? "Copié" : "Tout copier";
  return (
    <div className="code-box">
      <pre className="code-block">{children ?? <code>{text}</code>}</pre>
      {text && (
        <button
          type="button"
          className="icon-button code-box__copy"
          title={label}
          aria-label={label}
          onClick={() => void copy()}
        >
          {copied ? <Check size={15} aria-hidden /> : <Copy size={15} aria-hidden />}
        </button>
      )}
    </div>
  );
}
