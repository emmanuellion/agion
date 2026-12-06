import { useMemo, useState } from "react";
import { Search } from "lucide-react";
import { cn } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

export interface PaletteAction {
  id: string;
  label: string;
  /** Shortcut or current value, shown on the right. */
  hint?: string;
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
  const matches = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return needle
      ? actions.filter((action) => action.label.toLowerCase().includes(needle))
      : actions;
  }, [actions, query]);

  const run = (action: PaletteAction | undefined) => {
    if (!action) return;
    onClose();
    action.run();
  };

  return (
    <Dialog label="Commandes" onClose={onClose} placement="top" className="palette">
      <label className="palette__search">
        <Search size={15} aria-hidden />
        <input
          value={query}
          data-autofocus
          placeholder="Chercher une commande"
          aria-label="Chercher une commande"
          onChange={(event) => {
            setQuery(event.target.value);
            setIndex(0);
          }}
          onKeyDown={(event) => {
            if (event.key === "ArrowDown") {
              event.preventDefault();
              setIndex((value) => Math.min(value + 1, matches.length - 1));
            } else if (event.key === "ArrowUp") {
              event.preventDefault();
              setIndex((value) => Math.max(value - 1, 0));
            } else if (event.key === "Enter") {
              run(matches[index]);
            } else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
              // The global shortcut is off while a dialog is open, so the palette closes itself.
              event.preventDefault();
              onClose();
            }
          }}
        />
      </label>
      <ul className="palette__list" role="listbox">
        {matches.length === 0 && <li className="palette__empty">Aucune commande pour « {query} ».</li>}
        {matches.map((action, position) => (
          <li key={action.id} role="option" aria-selected={position === index}>
            <button
              type="button"
              className={cn("palette__item", position === index && "is-active")}
              onMouseMove={() => setIndex(position)}
              onClick={() => run(action)}
              tabIndex={-1}
            >
              <span>{action.label}</span>
              {action.hint && <span className="palette__hint">{action.hint}</span>}
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}
