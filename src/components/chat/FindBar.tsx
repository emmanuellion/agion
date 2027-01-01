import { useEffect, useRef } from "react";
import { ChevronDown, ChevronUp, X } from "lucide-react";

interface Props {
  query: string;
  /** Changes when the search is asked for again: the field takes the focus. Not at 0. */
  asked: number;
  onQuery: (query: string) => void;
  /** Place of the passage shown among those found, from 0. */
  at: number;
  count: number;
  onStep: (by: number) => void;
  onClose: () => void;
}

/** Searches in the conversation on screen. */
export function FindBar({ query, asked, onQuery, at, count, onStep, onClose }: Props) {
  const field = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!asked) return;
    field.current?.focus({ preventScroll: true });
    field.current?.select();
  }, [asked]);

  return (
    <div className="find" role="search">
      <input
        ref={field}
        type="text"
        value={query}
        onChange={(event) => onQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            onStep(event.shiftKey ? -1 : 1);
          } else if (event.key === "Escape") {
            event.preventDefault();
            onClose();
          }
        }}
        placeholder="Chercher dans la conversation"
        aria-label="Chercher dans la conversation"
        spellCheck={false}
      />
      <span className="find__count" role="status">
        {query.trim() && (count > 0 ? `${at + 1} sur ${count}` : "Aucun résultat")}
      </span>
      <button
        type="button"
        className="icon-button"
        onClick={() => onStep(-1)}
        disabled={count === 0}
        title="Passage précédent (Maj+Entrée)"
        aria-label="Passage précédent"
      >
        <ChevronUp size={14} aria-hidden />
      </button>
      <button
        type="button"
        className="icon-button"
        onClick={() => onStep(1)}
        disabled={count === 0}
        title="Passage suivant (Entrée)"
        aria-label="Passage suivant"
      >
        <ChevronDown size={14} aria-hidden />
      </button>
      <button
        type="button"
        className="icon-button"
        onClick={onClose}
        title="Fermer la recherche (Échap)"
        aria-label="Fermer la recherche"
      >
        <X size={14} aria-hidden />
      </button>
    </div>
  );
}
