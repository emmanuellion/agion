import {
  Fragment,
  useCallback,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "../../lib/format";
import { matches } from "../../lib/models";
import { useDismiss } from "../../hooks/useDismiss";

/** Past this many items, a list that can be searched gets its field. */
const SEARCH_FROM = 8;

export interface MenuItem<T extends string> {
  id: T;
  label: string;
  /** Set apart beside the label, to tell two items of the same name. */
  detail?: string;
  description?: string;
  /** Short state shown after the label, "Par défaut" for example. */
  badge?: string;
  disabled?: boolean;
  /** Also stands for the item in use, listed a second time under another id. */
  current?: boolean;
  /** Heading shown above the first item of each group. */
  group?: string;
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
  /** Name of the search field of a long list. Without one, there is no search. */
  search?: string;
}

/** Button that opens a list above itself, or below when there is more room: one choice among several, or actions. */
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
  search,
}: Props<T>) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  /** Where the settings page stood when the list opened. */
  const scrolled = useRef(0);

  const close = useCallback(() => {
    setOpen(false);
    // Beside the message, the next thing to do is to write it.
    const field = trigger.current?.closest(".composer")?.querySelector("textarea");
    (field ?? trigger.current)?.focus();
  }, []);
  useDismiss(root, open, close);

  // Opened upwards from the middle of the screen, a long list would lose its
  // heading and its search field above the edge of the conversation.
  useLayoutEffect(() => {
    const popover = list.current;
    const anchor = popover?.offsetParent;
    if (!open || !popover || !anchor || popover.offsetTop >= 0) return;
    // The settings cut what runs over their edges, on every side.
    const settings = popover.closest(".settings__content");
    // The search field, focused before the list has its place, made the page scroll.
    if (settings) settings.scrollTop = scrolled.current;
    const page = settings?.getBoundingClientRect();
    const edge = (page ?? popover.closest(".main")?.getBoundingClientRect())?.top ?? 0;
    const box = anchor.getBoundingClientRect();
    const above = box.top - edge - 14;
    const below = (page?.bottom ?? window.innerHeight) - box.bottom - 14;
    // On the home screen the composer is in the middle: the larger side is often below.
    const down = above < popover.offsetHeight && below > above;
    popover.classList.toggle("is-down", down);
    popover.style.setProperty("--menu-room", `${Math.max(down ? below : above, 160)}px`);
    if (page) {
      const over = box.left + popover.offsetWidth + 14 - page.right;
      popover.style.left = `${-Math.max(over, 0)}px`;
    }
  }, [open]);

  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const options = Array.from(
      list.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [],
    );
    const current = options.indexOf(document.activeElement as HTMLButtonElement);
    const next = event.key === "ArrowDown" ? current + 1 : current < 0 ? -1 : current - 1;
    options[(next + options.length) % options.length]?.focus();
  };

  const searched = search !== undefined && items.length > SEARCH_FROM;
  const shown = searched
    ? items.filter((item) => matches(query, item.label, item.detail, item.group))
    : items;
  const pick = (id: T) => {
    onSelect(id);
    close();
  };

  return (
    <div className="menu" ref={root}>
      <button
        ref={trigger}
        type="button"
        className={cn("menu__trigger", tone === "warning" && "is-warning")}
        onClick={() => {
          if (!open) onOpen?.();
          scrolled.current = root.current?.closest(".settings__content")?.scrollTop ?? 0;
          setQuery("");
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
          {searched && (
            <input
              type="search"
              className="menu__search"
              value={query}
              placeholder={search}
              aria-label={search}
              autoFocus
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                // The button gets the focus back: the same key press would open the list again.
                event.preventDefault();
                const first = shown.find((item) => !item.disabled);
                if (first) pick(first.id);
              }}
            />
          )}
          <div className="menu__items">
            {items.length === 0 && empty && <div className="menu__empty">{empty}</div>}
            {items.length > 0 && shown.length === 0 && (
              <div className="menu__empty">Aucun résultat.</div>
            )}
            {shown.map((item, index) => (
              <Fragment key={item.id}>
                {item.group && item.group !== shown[index - 1]?.group && (
                  <div className="menu__group">{item.group}</div>
                )}
                <button
                  type="button"
                  role={value === undefined ? "menuitem" : "menuitemradio"}
                  aria-checked={
                    value === undefined ? undefined : item.id === value || Boolean(item.current)
                  }
                  className="menu__item"
                  disabled={item.disabled}
                  autoFocus={!searched && (value === undefined ? index === 0 : item.id === value)}
                  onClick={() => pick(item.id)}
                >
                  <span className="menu__text">
                    <span className="menu__label">
                      {item.label}
                      {item.detail && <span className="menu__detail"> {item.detail}</span>}
                      {item.badge && <span className="menu__badge">{item.badge}</span>}
                    </span>
                    {item.description && <span className="menu__desc">{item.description}</span>}
                  </span>
                  {(item.id === value || item.current) && (
                    <Check size={14} className="menu__check" aria-hidden />
                  )}
                </button>
              </Fragment>
            ))}
          </div>
          {footer && <div className="menu__footer">{footer(close)}</div>}
        </div>
      )}
    </div>
  );
}
