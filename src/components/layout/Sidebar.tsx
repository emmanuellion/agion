import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import {
  ChevronLeft,
  ChevronRight,
  FolderKanban,
  MoreHorizontal,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
} from "lucide-react";
import type { ServerStatus, SessionSummary } from "../../lib/types";
import { api } from "../../lib/api";
import type { RunMark } from "../../hooks/useAgentRun";
import type { CreditBadge } from "../../hooks/useCredit";
import { cn, dayBucket, shortcut } from "../../lib/format";
import { useDismiss } from "../../hooks/useDismiss";

interface Props {
  sessions: SessionSummary[];
  currentId: string | null;
  /** Runs in progress, or finished and not seen yet, by conversation. */
  runs: Record<string, RunMark>;
  /** Null when a remote API is used: there is no local server to report on. */
  server: ServerStatus | null;
  modelName: string;
  /** Name of the API service in use; null for the local model. */
  serviceName: string | null;
  /** Credit left on that service, when it is known. */
  credit?: CreditBadge | null;
  /** New version, downloaded and waiting for a restart. */
  update?: string | null;
  onUpdate?: () => void;
  onNew: () => void;
  onSelect: (id: string) => void;
  onDelete: (session: SessionSummary) => void;
  onRename: (id: string, title: string) => void;
  /** Null takes the conversation out of its project. */
  onMove: (id: string, collection: string | null) => void;
  /** Keeps a conversation at the top of the list, or lets it go back. */
  onPin: (id: string, pinned: boolean) => void;
  /** Opens the settings of a project: name, instructions, folder. */
  onOpenProject: (name: string) => void;
  onNewInProject: (name: string) => void;
  onOpenSettings: () => void;
  onOpenServer: () => void;
}

/** What is being typed in the list: a title, or the name of a new project. */
type Editing = { kind: "session"; id: string } | { kind: "new"; id: string };

const SERVER_LABELS: Record<string, string> = {
  running: "Prêt sur cet ordinateur",
  starting: "Chargement du modèle",
  error: "Erreur du serveur local",
  stopped: "Serveur local arrêté",
};

export function Sidebar({
  sessions,
  currentId,
  runs,
  server,
  modelName,
  serviceName,
  credit,
  update,
  onUpdate,
  onNew,
  onSelect,
  onDelete,
  onRename,
  onMove,
  onPin,
  onOpenProject,
  onNewInProject,
  onOpenSettings,
  onOpenServer,
}: Props) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [folded, setFolded] = useState<Set<string>>(new Set());
  // Conversations whose messages hold the query, with the passage that matched.
  const [hits, setHits] = useState<Record<string, string>>({});

  useEffect(() => {
    const needle = query.trim();
    if (needle.length < 2) {
      setHits({});
      return;
    }
    let cancelled = false;
    // Waits for a pause in the typing: each search reads every conversation.
    const timer = window.setTimeout(() => {
      api
        .searchSessions(needle)
        .then((found) => {
          if (!cancelled) setHits(Object.fromEntries(found.map((hit) => [hit.id, hit.snippet])));
        })
        .catch(() => undefined);
    }, 200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query]);

  const names = useMemo(
    () =>
      [
        ...new Set(sessions.flatMap((session) => (session.collection ? [session.collection] : []))),
      ].sort((a, b) => a.localeCompare(b, "fr")),
    [sessions],
  );

  const { pinned, collections, days } = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const visible = needle
      ? sessions.filter(
          (session) =>
            session.id in hits ||
            `${session.title} ${session.preview} ${session.collection ?? ""}`
              .toLowerCase()
              .includes(needle),
        )
      : sessions;
    const collections = new Map<string, SessionSummary[]>(names.map((name) => [name, []]));
    const days = new Map<string, SessionSummary[]>();
    // A pinned conversation is listed once, at the top, not in its project or its day too.
    const pinned = visible.filter((session) => session.pinned);
    for (const session of visible) {
      if (session.pinned) continue;
      if (session.collection) {
        collections.get(session.collection)?.push(session);
      } else {
        const bucket = dayBucket(session.updated_at);
        days.set(bucket, [...(days.get(bucket) ?? []), session]);
      }
    }
    return {
      pinned,
      collections: [...collections].filter(([, items]) => items.length > 0),
      days: [...days],
    };
  }, [sessions, query, names, hits]);

  const state = server?.state ?? "running";
  const toggle = (name: string) =>
    setFolded((previous) => {
      const next = new Set(previous);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });

  const row = (session: SessionSummary) => (
    <SessionRow
      key={session.id}
      session={session}
      snippet={query.trim() ? hits[session.id] : undefined}
      current={session.id === currentId}
      mark={runs[session.id]}
      collections={names}
      editing={editing}
      setEditing={setEditing}
      onSelect={onSelect}
      onDelete={onDelete}
      onRename={onRename}
      onMove={onMove}
      onPin={onPin}
    />
  );

  return (
    <aside className="sidebar">
      <button
        type="button"
        className="sidebar__new"
        onClick={onNew}
        title={`Nouvelle conversation (${shortcut("N")})`}
      >
        <span className="sidebar__new-icon" aria-hidden>
          <Plus size={14} strokeWidth={2.5} />
        </span>
        Nouvelle conversation
      </button>

      <label className="sidebar__search">
        <Search size={14} aria-hidden />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Rechercher"
          aria-label="Rechercher dans les conversations"
        />
      </label>

      <nav className="sidebar__sessions" aria-label="Conversations">
        {pinned.length === 0 && collections.length === 0 && days.length === 0 && (
          <p className="sidebar__empty">
            {query ? "Aucune conversation ne correspond." : "Aucune conversation."}
          </p>
        )}
        {pinned.length > 0 && (
          <section>
            <h3>Épinglées</h3>
            {pinned.map(row)}
          </section>
        )}
        {collections.map(([name, items]) => {
          const open = !folded.has(name) || query.trim() !== "";
          return (
            <section key={name} className="collection">
              <div className="collection__head">
                <button
                  type="button"
                  className="collection__toggle"
                  onClick={() => toggle(name)}
                  aria-expanded={open}
                >
                  <ChevronRight
                    size={13}
                    className={cn("collection__chevron", open && "is-open")}
                    aria-hidden
                  />
                  <FolderKanban size={13} aria-hidden />
                  <span className="collection__name">{name}</span>
                  <span className="collection__count">{items.length}</span>
                </button>
                <button
                  type="button"
                  className="row-action"
                  onClick={() => onNewInProject(name)}
                  title="Nouvelle conversation dans ce projet"
                  aria-label={`Nouvelle conversation dans « ${name} »`}
                >
                  <Plus size={13} aria-hidden />
                </button>
                <button
                  type="button"
                  className="row-action"
                  onClick={() => onOpenProject(name)}
                  title="Consignes et dossier du projet"
                  aria-label={`Réglages du projet « ${name} »`}
                >
                  <SlidersHorizontal size={13} aria-hidden />
                </button>
              </div>
              {open && <div className="collection__items">{items.map(row)}</div>}
            </section>
          );
        })}
        {days.map(([bucket, items]) => (
          <section key={bucket}>
            <h3>{bucket}</h3>
            {items.map(row)}
          </section>
        ))}
      </nav>

      {update && (
        <button type="button" className="button sidebar__update" onClick={onUpdate}>
          Installer Agion {update}
        </button>
      )}
      <div className="sidebar__bottom">
        <button
          type="button"
          className="sidebar__status"
          onClick={server ? onOpenServer : onOpenSettings}
          title={server ? "Ouvrir le serveur local" : "Ouvrir les réglages du modèle"}
        >
          {/* The dot reports the local server; a remote service has no state to show. */}
          {server && <span className={cn("dot", `is-${state}`)} aria-hidden />}
          <span className="sidebar__status-text">
            <span className="sidebar__model-name">{modelName}</span>
            <span className="sidebar__model">
              {server
                ? server.unloaded
                  ? "Déchargé, rechargé au prochain message"
                  : (SERVER_LABELS[state] ?? SERVER_LABELS.stopped)
                : (serviceName ?? "Service en ligne")}
              {!server && credit && (
                <>
                  <span aria-hidden>{" · "}</span>
                  <span
                    className={cn("sidebar__credit", credit.low && "is-low")}
                    title={credit.title}
                  >
                    {credit.text}
                  </span>
                </>
              )}
            </span>
          </span>
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={onOpenSettings}
          title={`Réglages (${shortcut(",")})`}
          aria-label="Réglages"
        >
          <Settings size={16} aria-hidden />
        </button>
      </div>
    </aside>
  );
}

/** Moves the focus to the next or previous enabled row of a menu. */
function focusRow(menu: HTMLElement, step: 1 | -1) {
  const rows = Array.from(menu.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
  const at = rows.indexOf(document.activeElement as HTMLButtonElement);
  rows[(at + step + rows.length) % rows.length]?.focus();
}

function SessionRow({
  session,
  snippet,
  current,
  mark,
  collections,
  editing,
  setEditing,
  onSelect,
  onDelete,
  onRename,
  onMove,
  onPin,
}: {
  session: SessionSummary;
  /** Passage of its messages that matches the search. */
  snippet?: string;
  current: boolean;
  mark: RunMark | undefined;
  collections: string[];
  editing: Editing | null;
  setEditing: (editing: Editing | null) => void;
  onSelect: (id: string) => void;
  onDelete: (session: SessionSummary) => void;
  onRename: (id: string, title: string) => void;
  onMove: (id: string, collection: string | null) => void;
  onPin: (id: string, pinned: boolean) => void;
}) {
  const [menu, setMenu] = useState(false);
  const [view, setView] = useState<"root" | "projects">("root");
  const root = useRef<HTMLDivElement>(null);
  const busy = mark?.state === "running";
  const status = markStatus(mark);
  useDismiss(root, menu, () => setMenu(false));
  const act = (action: () => void) => () => {
    setMenu(false);
    action();
  };
  const rename = act(() => setEditing({ kind: "session", id: session.id }));
  const remove = act(() => onDelete(session));
  const pin = act(() => onPin(session.id, !session.pinned));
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
            r: rename,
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
        className={cn(
          "session",
          current && "is-current",
          menu && "is-menu-open",
          status && "has-status",
        )}
      >
        <button
          type="button"
          className="session__open"
          onClick={() => onSelect(session.id)}
          title={session.preview || session.title}
          aria-current={current}
          aria-label={status ? `${session.title}, ${status.label}` : undefined}
        >
          <span className="session__title">{session.title}</span>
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
          title="Renommer, classer ou supprimer"
          aria-label={`Actions pour « ${session.title} »`}
        >
          <MoreHorizontal size={14} aria-hidden />
        </button>
        {menu && (
          <div
            className="row-menu"
            role="menu"
            aria-label={session.title}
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
                  {session.pinned ? "Désépingler" : "Épingler"}
                  <kbd className="menu__hint" aria-hidden>
                    P
                  </kbd>
                </button>
                <button type="button" role="menuitem" className="menu__item" onClick={rename}>
                  Renommer
                  <kbd className="menu__hint" aria-hidden>
                    R
                  </kbd>
                </button>
                <div className="row-menu__separator" />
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
                    onClick={act(() => onMove(session.id, null))}
                  >
                    <span className="menu__label">Retirer de « {session.collection} »</span>
                  </button>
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
                  Supprimer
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
                      onClick={act(() => onMove(session.id, name))}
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
            if (value) onMove(session.id, value);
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
function NameInput({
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
