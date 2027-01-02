import { MessagesSquare, X } from "lucide-react";
import type { Quote } from "../../lib/types";
import { excerpt } from "../../lib/quotes";

/** Passages and conversations a message refers to: being written, or sent. */
export function Quotes({
  quotes,
  onRemove,
  reachable = () => true,
  onOpen,
}: {
  quotes: Quote[];
  onRemove?: (quote: Quote) => void;
  /** Whether the message a passage comes from is still there. */
  reachable?: (quote: Quote) => boolean;
  /** Goes to that message. */
  onOpen?: (quote: Quote) => void;
}) {
  if (quotes.length === 0) return null;
  return (
    <ul className="quotes" aria-label="Messages cités">
      {quotes.map((quote) => {
        const author = quote.role === "user" ? "Toi" : "L'agent";
        const text = (
          <>
            <span className="quote__author">
              {quote.session && <MessagesSquare size={12} aria-hidden />}
              {quote.session && <span className="quote__title">{quote.session.title}</span>}
              {(!quote.session || quote.text) && <span>{author}</span>}
            </span>
            <span className="quote__text">
              {quote.text ? excerpt(quote.text) : "Conversation entière"}
            </span>
          </>
        );
        return (
          <li key={`${quote.id} ${quote.text}`} className="quote">
            {onOpen && reachable(quote) ? (
              <button
                type="button"
                className="quote__body"
                onClick={() => onOpen(quote)}
                title={quote.text ? "Aller au message cité" : "Ouvrir la conversation citée"}
              >
                {text}
              </button>
            ) : (
              <div className="quote__body" title={quote.text || undefined}>
                {text}
              </div>
            )}
            {onRemove && (
              <button
                type="button"
                className="icon-button"
                onClick={() => onRemove(quote)}
                title="Retirer la citation"
                aria-label="Retirer la citation"
              >
                <X size={14} aria-hidden />
              </button>
            )}
          </li>
        );
      })}
    </ul>
  );
}
