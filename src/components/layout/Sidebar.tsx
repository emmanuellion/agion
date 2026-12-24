import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from "react";
import {
  ChevronLeft,
  ChevronRight,
  Columns2,
  FolderKanban,
  MessageCircle,
  MoreHorizontal,
  Pin,
  PinOff,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import type { ServerStatus, SessionSummary } from "../../lib/types";
import { api } from "../../lib/api";
import type { RunMark } from "../../hooks/useAgentRun";
import type { CreditBadge } from "../../hooks/useCredit";
import type { TodayUsage } from "../../hooks/useTodayUsage";
import { formatMoney, formatTokens } from "../../lib/usage";
import { cn, dayBucket, shortcut } from "../../lib/format";
import { COLORS } from "../../lib/look";
import { enumeration } from "../../lib/schedule";
import { splitOf, type Split } from "../../lib/splits";
import { useDismiss } from "../../hooks/useDismiss";
import { Menu } from "../ui/Menu";

interface Props {
  sessions: SessionSummary[];
  currentId: string | null;
  /** Conversations that open side by side. */
  splits: Split[];
  /** A press on a conversation: it may become a drag beside those on screen. */
  onDrag: (press: PointerEvent, session: SessionSummary) => void;
  /** Opens a conversation beside those on screen. */
  onBeside: (id: string) => void;
  onSeparate: (id: string) => void;
  /** Runs in progress, or finished and not seen yet, by conversation. */
  runs: Record<string, RunMark>;
  /** Null when a remote API is used: there is no local server to report on. */
  server: ServerStatus | null;
  /** What the day consumed on the connection in use; null while it is read. */
  today?: TodayUsage | null;
  /** Name of the API service in use; null for the local model. */
  serviceName: string | null;
  /** Credit left on that service, when it is known. */
  credit?: CreditBadge | null;
  /** New version, downloaded and waiting for a restart. */
  update?: string | null;
  onUpdate?: () => void;
  onNew: () => void;
  /** A free talk, without a folder. */
  onNewChat: () => void;
  onSelect: (id: string) => void;
  onDelete: (sessions: SessionSummary[]) => void;
  onDuplicate: (id: string) => void;
  onRename: (id: string, title: string) => void;
  /** Null takes the conversations out of their project. */
  onMove: (ids: string[], collection: string | null) => void;
  /** Keeps conversations at the top of the list, or lets them go back. */
  onPin: (ids: string[], pinned: boolean) => void;
  /** "#rrggbb", or null for none. */
  onColor: (id: string, color: string | null) => void;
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
  starting: "Chargement du model",
  error: "Erreur du serveur local",
  stopped: "Serveur local arrêté",
};

export function Sidebar({
  sessions,
  currentId,
  splits,
  onDrag,
  onBeside,
  onSeparate,
  runs,
  server,
  today,
  serviceName,
  credit,
  update,
  onUpdate,
  onNew,
  onNewChat,
  onSelect,
  onDelete,
  onDuplicate,
  onRename,
  onMove,
  onPin,
  onColor,
  onOpenProject,
  onNewInProject,
  onOpenSettings,
  onOpenServer,
}: Props) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  /** Where a Shift + click starts from: the last one clicked. */
  const anchor = useRef<string | null>(null);
  /** The name of a new project for the selection is being typed. */
  const [naming, setNaming] = useState(false);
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
    const collections = new Map<string, SessionSummary[][]>(names.map((name) => [name, []]));
    const days = new Map<string, SessionSummary[][]>();
    const pinned: SessionSummary[][] = [];
    const listed = new Set<string>();
    for (const session of visible) {
      if (listed.has(session.id)) continue;
      // Conversations side by side make one block, where the latest of them goes.
      const together = (splitOf(splits, session.id) ?? []).flatMap(
        (id) => visible.find((item) => item.id === id) ?? [],
      );
      const group = together.length > 1 ? together : [session];
      for (const item of group) listed.add(item.id);
      // A pinned conversation is listed once, at the top, not in its project or its day too.
      if (group.some((item) => item.pinned)) {
        pinned.push(group);
      } else if (session.collection) {
        collections.get(session.collection)?.push(group);
      } else {
        const bucket = dayBucket(session.updated_at);
        days.set(bucket, [...(days.get(bucket) ?? []), group]);
      }
    }
    return {
      pinned,
      collections: [...collections].filter(([, items]) => items.length > 0),
      days: [...days],
    };
  }, [sessions, splits, query, names, hits]);

  const state = server?.state ?? "running";
  const toggle = (name: string) =>
    setFolded((previous) => {
      const next = new Set(previous);
      if (next.has(name)) next.delete(name);
      else next.add(name);
      return next;
    });

  // Several conversations, picked with Ctrl or Shift. Only what is in sight counts:
  // a row hidden by the search or a closed project is never acted upon.
  const isOpen = (name: string) => !folded.has(name) || query.trim() !== "";
  const listed = [
    ...pinned,
    ...collections.flatMap(([name, items]) => (isOpen(name) ? items : [])),
    ...days.flatMap(([, items]) => items),
  ].flat();
  const chosen = listed.filter((session) => selected.has(session.id));
  const chosenIds = chosen.map((session) => session.id);
  const working = chosen.some((session) => runs[session.id]?.state === "running");
  const allPinned = chosen.every((session) => session.pinned);
  const unselect = () => {
    setSelected(new Set());
    setNaming(false);
  };
  const press = (event: MouseEvent, id: string) => {
    if (event.shiftKey) {
      const at = listed.findIndex((session) => session.id === id);
      const from = listed.findIndex((session) => session.id === (anchor.current ?? currentId));
      const [first, last] = from < 0 ? [at, at] : [Math.min(from, at), Math.max(from, at)];
      const range = listed.slice(first, last + 1).map((session) => session.id);
      setSelected(new Set(event.ctrlKey || event.metaKey ? [...chosenIds, ...range] : range));
      return;
    }
    anchor.current = id;
    if (event.ctrlKey || event.metaKey) {
      setSelected(
        new Set(selected.has(id) ? chosenIds.filter((other) => other !== id) : [...chosenIds, id]),
      );
      return;
    }
    unselect();
    onSelect(id);
  };
  const actOnAll = (action: (ids: string[]) => void) => {
    action(chosenIds);
    unselect();
  };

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
      selected={selected.has(session.id)}
      group={selected.has(session.id) ? chosen : [session]}
      busy={selected.has(session.id) ? working : runs[session.id]?.state === "running"}
      onUnselect={unselect}
      onPress={press}
      onDelete={onDelete}
      onDuplicate={onDuplicate}
      onRename={onRename}
      onMove={onMove}
      onPin={onPin}
      onColor={onColor}
      paired={splitOf(splits, session.id) !== undefined}
      onDrag={onDrag}
      onBeside={onBeside}
      onSeparate={onSeparate}
    />
  );
  const block = (group: SessionSummary[]) =>
    group.length === 1 ? (
      row(group[0])
    ) : (
      <div
        key={group[0].id}
        className={cn("pair", group.some((item) => item.id === currentId) && "is-open")}
        role="group"
        aria-label={`Côte à côte : ${enumeration.format(group.map((item) => item.title))}`}
      >
        {group.map(row)}
      </div>
    );

  return (
    <aside className="sidebar">
      <button
        type="button"
        className="sidebar__new"
        onClick={onNew}
        title={`L'agent travaille sur les fichiers du dossier choisi (${shortcut("N")})`}
      >
        <span className="sidebar__new-icon" aria-hidden>
          <Plus size={14} strokeWidth={2.5} />
        </span>
        Travailler dans un dossier
      </button>
      <button
        type="button"
        className="sidebar__new is-chat"
        onClick={onNewChat}
        title="Poser une question, discuter, chercher sur le web, sans choisir de dossier"
      >
        <span className="sidebar__new-icon" aria-hidden>
          <MessageCircle size={14} />
        </span>
        Discuter librement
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

      <nav
        className="sidebar__sessions"
        aria-label="Conversations"
        onKeyDown={(event) => {
          if (chosen.length === 0 || event.target instanceof HTMLInputElement) return;
          if (event.key === "Escape") unselect();
          if (event.key === "Delete" && !working) onDelete(chosen);
        }}
      >
        {pinned.length === 0 && collections.length === 0 && days.length === 0 && (
          <p className="sidebar__empty">
            {query ? "Aucune conversation ne correspond." : "Aucune conversation."}
          </p>
        )}
        {pinned.length > 0 && (
          <section>
            <h3>Épinglées</h3>
            {pinned.map(block)}
          </section>
        )}
        {collections.map(([name, items]) => {
          const open = isOpen(name);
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
                  <span className="collection__count">{items.flat().length}</span>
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
                  title="Instructions et dossier du projet"
                  aria-label={`Réglages du projet « ${name} »`}
                >
                  <SlidersHorizontal size={13} aria-hidden />
                </button>
              </div>
              {open && <div className="collection__items">{items.map(block)}</div>}
            </section>
          );
        })}
        {days.map(([bucket, items]) => (
          <section key={bucket}>
            <h3>{bucket}</h3>
            {items.map(block)}
          </section>
        ))}
      </nav>

      {chosen.length > 0 &&
        (naming ? (
          <NameInput
            initial=""
            label="Nom du nouveau projet"
            onDone={(value) => {
              setNaming(false);
              if (value) actOnAll((ids) => onMove(ids, value));
            }}
          />
        ) : (
          <div className="selection" role="toolbar" aria-label="Actions sur la sélection">
            <span className="selection__count" role="status">
              {chosen.length} {chosen.length > 1 ? "sélectionnées" : "sélectionnée"}
            </span>
            <button
              type="button"
              className="icon-button"
              onClick={() => actOnAll((ids) => onPin(ids, !allPinned))}
              title={allPinned ? "Désépingler" : "Épingler"}
              aria-label={allPinned ? "Désépingler la sélection" : "Épingler la sélection"}
            >
              {allPinned ? <PinOff size={15} aria-hidden /> : <Pin size={15} aria-hidden />}
            </button>
            <Menu
              label="Ranger dans un projet"
              items={[
                ...names.map((name) => ({ id: `in:${name}`, label: name })),
                ...(chosen.some((session) => session.collection)
                  ? [{ id: "out", label: "Retirer du projet" }]
                  : []),
              ]}
              onSelect={(id) =>
                actOnAll((ids) => onMove(ids, id === "out" ? null : id.slice("in:".length)))
              }
              footer={(close) => (
                <button
                  type="button"
                  className="link"
                  onClick={() => {
                    close();
                    setNaming(true);
                  }}
                >
                  Nouveau projet
                </button>
              )}
            >
              <FolderKanban size={15} aria-hidden />
            </Menu>
            <button
              type="button"
              className="icon-button"
              onClick={() => onDelete(chosen)}
              disabled={working}
              title={working ? "Arrête d'abord la génération en cours" : "Supprimer (Suppr)"}
              aria-label="Supprimer la sélection"
            >
              <Trash2 size={15} aria-hidden />
            </button>
            <button
              type="button"
              className="icon-button"
              onClick={unselect}
              title="Annuler la sélection (Échap)"
              aria-label="Annuler la sélection"
            >
              <X size={15} aria-hidden />
            </button>
          </div>
        ))}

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
          title={
            server
              ? "Ce que le model local a consommé aujourd'hui. Ouvre le serveur local."
              : "Ce que tes appels ont consommé aujourd'hui, sous-agents et tools compris. Ouvre les réglages du model."
          }
        >
          {/* The dot reports the local server; a remote service has no state to show. */}
          {server && <span className={cn("dot", `is-${state}`)} aria-hidden />}
          <span className="sidebar__status-text">
            <span className="sidebar__model-name">{todayMain(today)}</span>
            <span className="sidebar__model">
              {server ? (
                server.unloaded ? (
                  "Déchargé, rechargé au prochain message"
                ) : (
                  (SERVER_LABELS[state] ?? SERVER_LABELS.stopped)
                )
              ) : (
                <>
                  {today && today.cost && today.tokens > 0 && (
                    <span>{`${formatTokens(today.tokens)} tokens`}</span>
                  )}
                  {today && today.cost && today.tokens > 0 && credit && (
                    <span aria-hidden>{" · "}</span>
                  )}
                  {credit ? (
                    <span
                      className={cn("sidebar__credit", credit.low && "is-low")}
                      title={credit.title}
                    >
                      {credit.text}
                    </span>
                  ) : (
                    !(today && today.cost && today.tokens > 0) &&
                    (serviceName ?? "Service en ligne")
                  )}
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

/** The big line of the sidebar: what the day cost, or what it consumed. */
export function todayMain(today: TodayUsage | null | undefined): string {
  if (!today) return "Aujourd'hui";
  if (today.tokens === 0) return "Aucun usage aujourd'hui";
  if (today.cost) return `${formatMoney(today.cost.amount, today.cost.currency)} aujourd'hui`;
  return `${formatTokens(today.tokens)} tokens aujourd'hui`;
}

/** Ctrl, ⌘ or Shift held: the click picks conversations instead of opening one. */
const isPicking = (event: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) =>
  event.ctrlKey || event.metaKey || event.shiftKey;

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
  onDelete: Props["onDelete"];
  onDuplicate: Props["onDuplicate"];
  onRename: (id: string, title: string) => void;
  onMove: Props["onMove"];
  onPin: Props["onPin"];
  onColor: (id: string, color: string | null) => void;
  /** Opens side by side with others. */
  paired: boolean;
  onDrag: Props["onDrag"];
  onBeside: Props["onBeside"];
  onSeparate: Props["onSeparate"];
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
        className={cn(
          "session",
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
