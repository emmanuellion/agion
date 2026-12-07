import { useCallback, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "../../lib/format";
import { useDismiss } from "../../hooks/useDismiss";

export interface MenuItem<T extends string> {
  id: T;
  label: string;
  description?: string;
  /** Short state shown after the label, "Par défaut" for example. */
  badge?: string;
  disabled?: boolean;
}

interface Props<T extends string> {
  /** Accessible name of the menu, also its heading. */
  label: string;
  /** The item in use. Without one, the items are actions, not a choice. */
  value?: T;
  items: Array<MenuItem<T>>;
  onSelect: (id: T) => void;
  /** Content of the button that opens the menu. */
  children: ReactNode;
  disabled?: boolean;
  /** Extra row under the items, a link to the full settings for example. */
  footer?: (close: () => void) => ReactNode;
  tone?: "default" | "warning";
  /** Called each time the list opens, to load its items for example. */
  onOpen?: () => void;
  /** Shown in place of the items while there is none. */
  empty?: ReactNode;
}

/** Button that opens a list above itself: one choice among several, or actions. */
export function Menu<T extends string>({
  label,
  value,
  items,
  onSelect,
  children,
  disabled,
  footer,
  tone = "default",
  onOpen,
  empty,
}: Props<T>) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const close = useCallback(() => {
    setOpen(false);
    trigger.current?.focus();
  }, []);
  useDismiss(root, open, close);

  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const options = Array.from(
      list.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [],
    );
    const current = options.indexOf(document.activeElement as HTMLButtonElement);
    const step = event.key === "ArrowDown" ? 1 : -1;
    options[(current + step + options.length) % options.length]?.focus();
  };

  return (
    <div className="menu" ref={root}>
      <button
        ref={trigger}
        type="button"
        className={cn("menu__trigger", tone === "warning" && "is-warning")}
        onClick={() => {
          if (!open) onOpen?.();
          setOpen(!open);
        }}
        disabled={disabled}
        aria-haspopup="menu"
        aria-expanded={open}
        title={label}
      >
        {children}
        <ChevronDown size={12} className={cn("menu__chevron", open && "is-open")} aria-hidden />
      </button>

      {open && (
        <div className="menu__popover" role="menu" aria-label={label} ref={list} onKeyDown={move}>
          <div className="menu__heading">{label}</div>
          {items.length === 0 && empty && <div className="menu__empty">{empty}</div>}
          {items.map((item, index) => (
            <button
              type="button"
              key={item.id}
              role={value === undefined ? "menuitem" : "menuitemradio"}
              aria-checked={value === undefined ? undefined : item.id === value}
              className="menu__item"
              disabled={item.disabled}
              autoFocus={value === undefined ? index === 0 : item.id === value}
              onClick={() => {
                onSelect(item.id);
                close();
              }}
            >
              <span className="menu__text">
                <span className="menu__label">
                  {item.label}
                  {item.badge && <span className="menu__badge">{item.badge}</span>}
                </span>
                {item.description && <span className="menu__desc">{item.description}</span>}
              </span>
              {item.id === value && <Check size={14} className="menu__check" aria-hidden />}
            </button>
          ))}
          {footer && <div className="menu__footer">{footer(close)}</div>}
        </div>
      )}
    </div>
  );
}
