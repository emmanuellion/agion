import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Search, X } from "lucide-react";

export interface PaletteAction {
  id: string;
  label: string;
  hint?: string;
  icon?: ReactNode;
  run: () => void;
}

export function CommandPalette({
  actions,
  onClose,
}: {
  actions: PaletteAction[];
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const filtered = useMemo(() => {
    const value = query.trim().toLowerCase();
    if (!value) return actions;
    return actions.filter(
      (action) =>
        action.label.toLowerCase().includes(value) ||
        action.hint?.toLowerCase().includes(value),
    );
  }, [actions, query]);

  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  useEffect(() => {
    setIndex(0);
  }, [query]);

  const run = (action: PaletteAction | undefined) => {
    if (!action) return;
    onClose();
    action.run();
  };

  return (
    <div className="palette-backdrop" role="presentation" onMouseDown={onClose}>
      <div
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label="Palette de commandes"
        onMouseDown={(event) => event.stopPropagation()}
      >
        <div className="palette__search">
          <Search size={16} />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") onClose();
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setIndex((value) => Math.min(value + 1, filtered.length - 1));
              }
              if (event.key === "ArrowUp") {
                event.preventDefault();
                setIndex((value) => Math.max(value - 1, 0));
              }
              if (event.key === "Enter") run(filtered[index]);
            }}
            placeholder="Que veux-tu faire ?"
          />
          <button type="button" className="icon-button" onClick={onClose} title="Fermer">
            <X size={15} />
          </button>
        </div>
        <div className="palette__list">
          {filtered.length === 0 && <div className="palette__empty">Aucune commande.</div>}
          {filtered.map((action, itemIndex) => (
            <button
              type="button"
              key={action.id}
              className={`palette__item ${itemIndex === index ? "is-active" : ""}`}
              onMouseEnter={() => setIndex(itemIndex)}
              onClick={() => run(action)}
            >
              <span className="palette__icon">{action.icon}</span>
              <span className="palette__text">
                <strong>{action.label}</strong>
                {action.hint && <span>{action.hint}</span>}
              </span>
            </button>
          ))}
        </div>
        <div className="palette__foot">
          <span>↑↓ naviguer</span>
          <span>↵ exécuter</span>
          <span>esc fermer</span>
        </div>
      </div>
    </div>
  );
}
