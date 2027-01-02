import { useMemo, useState } from "react";
import { Search } from "lucide-react";
import { cn, plain } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

export interface PaletteAction {
  id: string;
  /** Heading the action is listed under, or none when empty; actions of a group are given next to each other. */
  group: string;
  label: string;
  /** Listed only in search results: conversations would bury the commands. */
  searchOnly?: boolean;
  /** Shortcut or current value, shown on the right. */
  hint?: string;
  run: () => void;
}

export function CommandPalette({
  actions,
  onClose,
  label = "Commandes",
  placeholder = "Chercher une commande ou une conversation",
}: {
  actions: PaletteAction[];
  label?: string;
  placeholder?: string;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const matches = useMemo(() => {
    const needle = plain(query.trim());
    return needle
      ? actions.filter((action) => plain(action.label).includes(needle))
      : actions.filter((action) => !action.searchOnly);
  }, [actions, query]);

  const run = (action: PaletteAction | undefined) => {
    if (!action) return;
    onClose();
    action.run();
  };

  return (
    <Dialog label={label} onClose={onClose} placement="top" className="palette">
      <label className="palette__search">
        <Search size={15} aria-hidden />
        <input
          value={query}
          data-autofocus
          placeholder={placeholder}
          aria-label={placeholder}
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
        {matches.length === 0 && (
          <li className="palette__empty">Rien ne correspond à « {query} ».</li>
        )}
        {matches.map((action, position) => (
          <li
            key={action.id}
            role="option"
            aria-selected={position === index}
            data-group={
              action.group !== matches[position - 1]?.group ? action.group || undefined : undefined
            }
            // The arrows move past the visible rows: keep the active one in view.
            ref={
              position === index ? (el) => el?.scrollIntoView?.({ block: "nearest" }) : undefined
            }
          >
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
