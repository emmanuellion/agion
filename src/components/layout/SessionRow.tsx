import { useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Columns2,
  FolderKanban,
  MessageCircle,
  MoreHorizontal,
  Plus,
} from "lucide-react";
import type { SessionSummary } from "../../lib/types";
import type { RunMark } from "../../hooks/useAgentRun";
import { cn } from "../../lib/format";
import { COLORS } from "../../lib/look";
import { useDismiss } from "../../hooks/useDismiss";
import type { SidebarProps } from "./Sidebar";

/** What is being typed in the list: a title, or the name of a new project. */
export type Editing = { kind: "session"; id: string } | { kind: "new"; id: string };

/** Ctrl, ⌘ or Shift held: the click picks conversations instead of opening one. */
const isPicking = (event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) =>
  event.ctrlKey || event.metaKey || event.shiftKey;

/** Moves the focus to the next or previous enabled row of a menu. */
function focusRow(menu: HTMLElement, step: 1 | -1) {
  const rows = Array.from(menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
  const at = rows.indexOf(document.activeElement as HTMLButtonElement);
  rows[(at + step + rows.length) % rows.length]?.focus();
}

/** One conversation of the list, with its menu. */
export function SessionRow({
  session,
  snippet,
  current,
  dropOn,
  mark,
  collections,
  editing,
  setEditing,
  selected,
  group,
  busy,
  onUnselect,
  onPress,
  onDelete,
  onDuplicate,
  onRename,
  onMove,
  onPin,
  onColor,
  paired,
  onDrag,
  onBeside,
  onSeparate,
}: {
  session: SessionSummary;
  /** Passage of its messages that matches the search. */
  snippet?: string;
  current: boolean;
  /** Files are held over it. */
  dropOn: boolean;
  mark: RunMark | undefined;
  collections: string[];
  editing: Editing | null;
  setEditing: (editing: Editing | null) => void;
  /** Part of the selection of several. */
  selected: boolean;
  /** What its menu acts on: the whole selection when it is part of it. */
  group: SessionSummary[];
  /** One of them generates: they cannot be deleted. */
  busy: boolean;
  onUnselect: () => void;
  onPress: (event: MouseEvent, id: string) => void;
  onDelete: SidebarProps["onDelete"];
  onDuplicate: SidebarProps["onDuplicate"];
  onRename: (id: string, title: string) => void;
  onMove: SidebarProps["onMove"];
  onPin: SidebarProps["onPin"];
  onColor: (id: string, color: string | null) => void;
  /** Opens side by side with others. */
  paired: boolean;
  onDrag: SidebarProps["onDrag"];
  onBeside: SidebarProps["onBeside"];
  onSeparate: SidebarProps["onSeparate"];
}) {
  const [menu, setMenu] = useState(false);
  const [view, setView] = useState<"root" | "projects">("root");
  const root = useRef<HTMLDivElement>(null);
  const many = group.length > 1;
  const allPinned = group.every((item) => item.pinned);
  const status = markStatus(mark);
  useDismiss(root, menu, () => setMenu(false));
  const act = (action: () => void) => () => {
    setMenu(false);
    action();
  };
  const rename = act(() => setEditing({ kind: "session", id: session.id }));
  const remove = act(() => onDelete(group));
  const pin = act(() =>
    onPin(
      group.map((item) => item.id),
      !allPinned,
    ),
  );
  /** Arrows move between rows; the letters shown at the right act at once. */
  const onMenuKey = (event: KeyboardEvent<HTMLDivElement>) => {
    // ⌘R or Ctrl+D belong to the system, not to this menu.
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "arrowdown" || key === "arrowup") {
      event.preventDefault();
      focusRow(event.currentTarget, key === "arrowdown" ? 1 : -1);
      return;
    }
    const onSubmenu = document.activeElement?.hasAttribute("aria-haspopup");
    const actions: Record<string, (() => void) | false | undefined> =
      view === "projects"
        ? { arrowleft: () => setView("root") }
        : {
            arrowright: onSubmenu && (() => setView("projects")),
            p: pin,
            r: !many && rename,
            d: !busy && remove,
          };
    const run = actions[key];
    if (!run) return;
    // Otherwise the letter lands in the title field that opens.
    event.preventDefault();
    run();
  };

  if (editing?.kind === "session" && editing.id === session.id) {
    return (
      <NameInput
        initial={session.title}
        label="Titre de la conversation"
        onDone={(value) => {
          setEditing(null);
          if (value && value !== session.title) onRename(session.id, value);
        }}
      />
    );
  }

  return (
    <>
      <div
        ref={root}
        data-row={session.id}
        className={cn(
          "session",
          dropOn && "is-drop",
          current && "is-current",
          selected && "is-selected",
          menu && "is-menu-open",
          status && "has-status",
          session.color && "has-color",
        )}
        style={session.color ? ({ "--session": session.color } as CSSProperties) : undefined}
        onContextMenu={(event) => {
          event.preventDefault();
          if (menu) return;
          // As in a file explorer: a right click outside the selection drops it.
          if (!selected) onUnselect();
          setView("root");
          setMenu(true);
        }}
      >
        <button
          type="button"
          className="session__open"
          onClick={(event) => onPress(event, session.id)}
          onDoubleClick={(event) => !isPicking(event) && rename()}
          onPointerDown={(event) => !isPicking(event) && onDrag(event, session)}
          title={session.preview || session.title}
          aria-current={current}
          aria-label={status ? `${session.title}, ${status.label}` : undefined}
          aria-pressed={selected || undefined}
        >
          <span className="session__title">
            {session.chat && (
              <MessageCircle size={13} className="session__paired" aria-label="Discussion" />
            )}
            {paired && <Columns2 size={13} className="session__paired" aria-hidden />}
            {session.title}
          </span>
          {snippet && <span className="session__snippet">{snippet}</span>}
        </button>
        {status && <span className={cn("dot session__dot", status.className)} aria-hidden />}
        <button
          type="button"
          className="session__more"
          onClick={() => {
            setView("root");
            setMenu((value) => !value);
          }}
          aria-haspopup="menu"
          aria-expanded={menu}
          title="Renommer, colorer, classer ou supprimer"
          aria-label={`Actions pour « ${session.title} »`}
        >
          <MoreHorizontal size={14} aria-hidden />
        </button>
        {menu && (
          <div
            className="row-menu"
            role="menu"
            aria-label={many ? `${group.length} conversations` : session.title}
            // Remounted on each view so the first row takes the focus.
            key={view}
            onKeyDown={onMenuKey}
          >
            {view === "root" ? (
              <>
                <button
                  type="button"
                  role="menuitem"
                  className="menu__item"
                  autoFocus
                  onClick={pin}
                >
                  {allPinned ? "Désépingler" : "Épingler"}
                  <kbd className="menu__hint" aria-hidden>
                    P
                  </kbd>
                </button>
                {!many && (
                  <>
                    <button type="button" role="menuitem" className="menu__item" onClick={rename}>
                      Renommer
                      <kbd className="menu__hint" aria-hidden>
                        R
                      </kbd>
                    </button>
                    <div className="swatches" role="group" aria-label="Couleur">
                      {COLORS.map(([name, value]) => (
                        <button
                          type="button"
                          role="menuitemradio"
                          aria-checked={session.color === value}
                          key={value}
                          className="swatch"
                          style={{ background: value }}
                          title={name}
                          aria-label={name}
                          // The colour it already has: a second click takes it off.
                          onClick={act(() =>
                            onColor(session.id, session.color === value ? null : value),
                          )}
                        />
                      ))}
                      <input
                        type="color"
                        className="swatch"
                        title="Autre couleur"
                        aria-label="Autre couleur"
                        defaultValue={session.color ?? "#888888"}
                        // The native event, once the picker closes: React's fires at every move in it.
                        ref={(field) => {
                          if (field) field.onchange = act(() => onColor(session.id, field.value));
                        }}
                      />
                    </div>
                    {session.color && (
                      <button
                        type="button"
                        role="menuitem"
                        className="menu__item"
                        onClick={act(() => onColor(session.id, null))}
                      >
                        Retirer la couleur
                      </button>
                    )}
                    <div className="row-menu__separator" />
                    {paired ? (
                      <button
                        type="button"
                        role="menuitem"
                        className="menu__item"
                        onClick={act(() => onSeparate(session.id))}
                      >
                        Séparer
                      </button>
                    ) : (
                      !current && (
                        <button
                          type="button"
                          role="menuitem"
                          className="menu__item"
                          onClick={act(() => onBeside(session.id))}
                        >
                          Ouvrir à côté
                        </button>
                      )
                    )}
                    <button
                      type="button"
                      role="menuitem"
                      className="menu__item"
                      onClick={act(() => onDuplicate(session.id))}
                      disabled={busy}
                      title={busy ? "Attends la fin de la réponse" : undefined}
                    >
                      Dupliquer
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="menu__item"
                      aria-haspopup="menu"
                      onClick={() => setView("projects")}
                    >
                      Ranger dans un projet
                      <ChevronRight size={14} className="menu__hint" aria-hidden />
                    </button>
                    {session.collection && (
                      <button
                        type="button"
                        role="menuitem"
                        className="menu__item"
                        onClick={act(() => onMove([session.id], null))}
                      >
                        <span className="menu__label">Retirer de « {session.collection} »</span>
                      </button>
                    )}
                  </>
                )}
                <div className="row-menu__separator" />
                <button
                  type="button"
                  role="menuitem"
                  className="menu__item is-danger"
                  onClick={remove}
                  disabled={busy}
                  title={busy ? "Arrête d'abord la génération en cours" : undefined}
                >
                  {many ? `Supprimer les ${group.length} conversations` : "Supprimer"}
                  <kbd className="menu__hint" aria-hidden>
                    D
                  </kbd>
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  role="menuitem"
                  className="menu__item row-menu__back"
                  autoFocus
                  onClick={() => setView("root")}
                >
                  <ChevronLeft size={14} aria-hidden />
                  Ranger dans
                </button>
                <div className="row-menu__separator" />
                {collections
                  .filter((name) => name !== session.collection)
                  .map((name) => (
                    <button
                      type="button"
                      role="menuitem"
                      key={name}
                      className="menu__item"
                      onClick={act(() => onMove([session.id], name))}
                    >
                      <FolderKanban size={14} aria-hidden />
                      <span className="menu__label">{name}</span>
                    </button>
                  ))}
                <button
                  type="button"
                  role="menuitem"
                  className="menu__item"
                  onClick={act(() => setEditing({ kind: "new", id: session.id }))}
                >
                  <Plus size={14} aria-hidden />
                  Nouveau projet
                </button>
              </>
            )}
          </div>
        )}
      </div>
      {editing?.kind === "new" && editing.id === session.id && (
        <NameInput
          initial=""
          label="Nom du nouveau projet"
          onDone={(value) => {
            setEditing(null);
            if (value) onMove([session.id], value);
          }}
        />
      )}
    </>
  );
}

function markStatus(mark: RunMark | undefined): { label: string; className: string } | null {
  if (!mark) return null;
  if (mark.approval) return { label: "attend ta validation", className: "is-waiting" };
  if (mark.state === "running") return { label: "en cours", className: "is-working" };
  if (mark.state === "failed") return { label: "terminée sur une erreur", className: "is-error" };
  return { label: "réponse prête", className: "is-done" };
}

/** Inline text field: Enter or leaving it saves, Escape cancels with an empty value. */
export function NameInput({
  initial,
  label,
  onDone,
}: {
  initial: string;
  label: string;
  onDone: (value: string) => void;
}) {
  const [value, setValue] = useState(initial);
  const done = useRef(false);
  const finish = (next: string) => {
    if (done.current) return;
    done.current = true;
    onDone(next.trim());
  };
  return (
    <input
      className="sidebar__rename"
      value={value}
      autoFocus
      maxLength={80}
      aria-label={label}
      placeholder={label}
      onChange={(event) => setValue(event.target.value)}
      onFocus={(event) => event.target.select()}
      onBlur={() => finish(value)}
      onKeyDown={(event) => {
        if (event.key === "Enter") finish(value);
        if (event.key === "Escape") finish("");
      }}
    />
  );
}
