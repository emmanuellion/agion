import {
  createContext,
  Fragment,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { Check, ChevronDown } from "lucide-react";
import { cn } from "../../lib/format";
import { matches } from "../../lib/models";
import { useDismiss } from "../../hooks/useDismiss";

/** Past this many choices, the list gets its search field. */
const SEARCH_FROM = 8;
const TALLEST = 340;
/** Kept free around the list. */
const EDGE = 8;

export interface SelectOption<T> {
  id: T;
  label: string;
  /** Heading shown above the first choice of each group. */
  group?: string;
}

/** Name of the field a control sits in: a list says it without being told twice. */
export const FieldName = createContext<string | undefined>(undefined);

interface Props<T> {
  value: T;
  options: Array<SelectOption<T>>;
  onChange: (value: T) => void;
  disabled?: boolean;
  /** Accessible name, when no field gives it. */
  label?: string;
}

/** One choice among several: a box that shows it, and its list under it, over everything else. */
export function Select<T extends string | number>({
  value,
  options,
  onChange,
  disabled,
  label,
}: Props<T>) {
  const field = useContext(FieldName);
  const name = label ?? field;
  const id = useId();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const root = useRef<HTMLDivElement>(null);
  const box = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const typed = useRef({ text: "", at: 0 });

  const searched = options.length > SEARCH_FROM;
  const shown = searched
    ? options.filter((option) => matches(query, option.label, undefined, option.group))
    : options;

  const leave = useCallback(() => setOpen(false), []);
  const close = () => {
    setOpen(false);
    box.current?.focus({ preventScroll: true });
  };
  useDismiss(root, open, leave);

  // Placed on the window, not in the page: a page that scrolls would cut it.
  useLayoutEffect(() => {
    const popover = list.current;
    if (!open || !popover || !box.current) return;
    const from = box.current.getBoundingClientRect();
    const below = window.innerHeight - from.bottom - EDGE - 4;
    const above = from.top - EDGE - 4;
    popover.style.minWidth = `${from.width}px`;
    const down = below >= Math.min(popover.offsetHeight, TALLEST) || below >= above;
    popover.style.maxHeight = `${Math.min(TALLEST, down ? below : above)}px`;
    popover.style[down ? "top" : "bottom"] =
      `${down ? from.bottom + 4 : window.innerHeight - from.top + 4}px`;
    // A box on the right of its page lines up on that side with a wider list.
    const right = from.left + from.width / 2 > window.innerWidth / 2;
    const left = right ? from.right - popover.offsetWidth : from.left;
    const last = window.innerWidth - popover.offsetWidth - EDGE;
    popover.style.left = `${Math.max(EDGE, Math.min(left, last))}px`;

    const chosen = popover.querySelector<HTMLElement>('[aria-selected="true"]');
    const items = popover.querySelector<HTMLElement>(".select__items");
    if (chosen && items) {
      items.scrollTop = chosen.offsetTop - (items.clientHeight - chosen.offsetHeight) / 2;
    }
    const first = popover.querySelector<HTMLElement>("input") ?? chosen;
    (first ?? popover.querySelector<HTMLElement>("button"))?.focus({ preventScroll: true });
  }, [open]);

  // It would stay behind while its box leaves.
  useEffect(() => {
    if (!open) return;
    const onScroll = (event: Event) => {
      if (!list.current?.contains(event.target as Node)) leave();
    };
    window.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", leave);
    return () => {
      window.removeEventListener("scroll", onScroll, true);
      window.removeEventListener("resize", leave);
    };
  }, [open, leave]);

  const pick = (option: SelectOption<T>) => {
    close();
    if (option.id !== value) onChange(option.id);
  };

  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Tab") return close();
    const items = [...(list.current?.querySelectorAll<HTMLButtonElement>('[role="option"]') ?? [])];
    const inSearch = event.target instanceof HTMLInputElement;
    const at = items.indexOf(document.activeElement as HTMLButtonElement);
    let to: HTMLButtonElement | undefined;
    if (event.key === "ArrowDown") to = items[(at + 1) % items.length];
    else if (event.key === "ArrowUp") to = items[at <= 0 ? items.length - 1 : at - 1];
    else if (inSearch) return;
    else if (event.key === "Home") to = items[0];
    else if (event.key === "End") to = items[items.length - 1];
    else if (event.key.length === 1 && event.key !== " " && !event.metaKey && !event.ctrlKey) {
      // The first letters lead to a choice, as in the lists of the system.
      const now = Date.now();
      const text = (now - typed.current.at < 700 ? typed.current.text : "") + event.key;
      typed.current = { text, at: now };
      to = items.find((item) => item.textContent?.toLowerCase().startsWith(text.toLowerCase()));
    } else return;
    event.preventDefault();
    to?.focus();
  };

  return (
    <div className="select" ref={root}>
      <button
        type="button"
        ref={box}
        className="select__box"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label={name}
        disabled={disabled}
        onClick={() => {
          setQuery("");
          setOpen(!open);
        }}
        onKeyDown={(event) => {
          if (open || (event.key !== "ArrowDown" && event.key !== "ArrowUp")) return;
          event.preventDefault();
          setQuery("");
          setOpen(true);
        }}
      >
        <span className="select__value">
          {options.find((option) => option.id === value)?.label ?? String(value)}
        </span>
        <ChevronDown size={14} aria-hidden />
      </button>

      {open && (
        // In a label, a press on the edge of the list would press the box again.
        <div
          className="select__list"
          ref={list}
          onKeyDown={onKey}
          onClick={(event) => event.preventDefault()}
        >
          {searched && (
            <input
              type="search"
              className="select__search"
              value={query}
              placeholder="Rechercher"
              aria-label="Rechercher"
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                // The box gets the focus back: the same key press would open the list again.
                event.preventDefault();
                if (shown[0]) pick(shown[0]);
              }}
            />
          )}
          <div className="select__items" role="listbox" id={id} aria-label={name}>
            {shown.length === 0 && <div className="menu__empty">Aucun résultat.</div>}
            {shown.map((option, index) => (
              <Fragment key={option.id}>
                {option.group && option.group !== shown[index - 1]?.group && (
                  <div className="menu__group" role="presentation">
                    {option.group}
                  </div>
                )}
                <button
                  type="button"
                  role="option"
                  tabIndex={-1}
                  aria-selected={option.id === value}
                  className={cn("select__option", option.id === value && "is-selected")}
                  onClick={() => pick(option)}
                >
                  <span className="select__value">{option.label}</span>
                  {option.id === value && <Check size={14} aria-hidden />}
                </button>
              </Fragment>
            ))}
          </div>
        </div>
      )}
    </div>
  );
}
