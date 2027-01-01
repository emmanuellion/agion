import { useEffect, useMemo, useRef, useState, type MouseEvent, type PointerEvent } from "react";
import {
  ChevronRight,
  FolderKanban,
  MessageCircle,
  Pin,
  PinOff,
  Plus,
  Search,
  Settings,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import type { SearchHit, ServerStatus, SessionSummary } from "../../lib/types";
import { useShortcuts } from "../../hooks/useShortcuts";
import { api, errorMessage } from "../../lib/api";
import type { RunMark } from "../../hooks/useAgentRun";
import type { CreditBadge } from "../../hooks/useCredit";
import type { TodayUsage } from "../../hooks/useTodayUsage";
import { formatMoney, formatTokens } from "../../lib/usage";
import { cn, dayBucket, plain, shortcut } from "../../lib/format";
import { enumeration } from "../../lib/schedule";
import { splitOf, type Split } from "../../lib/splits";
import { Menu } from "../ui/Menu";
import { NameInput, SessionRow, type Editing } from "./SessionRow";

export interface SidebarProps {
  sessions: SessionSummary[];
  currentId: string | null;
  /** Conversations that open side by side. */
  splits: Split[];
  /** The one files are held over, about to open. */
  dropOn?: string | null;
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
  /** `words`: what the search found in the text of the conversation. */
  onSelect: (id: string, words?: string) => void;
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
  dropOn = null,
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
}: SidebarProps) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Editing | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  /** Where a Shift + click starts from: the last one clicked. */
  const anchor = useRef<string | null>(null);
  const list = useRef<HTMLElement>(null);
  /** The name of a new project for the selection is being typed. */
  const [naming, setNaming] = useState(false);
  const [folded, setFolded] = useState<Set<string>>(new Set());
  // Conversations whose messages hold the query, with the passage that matched.
  const [hits, setHits] = useState<Record<string, string>>({});
  // The ones close in meaning, best first: shown apart, the words are surer.
  const [near, setNear] = useState<SearchHit[]>([]);
  const [nearError, setNearError] = useState<string | null>(null);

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

  useEffect(() => {
    const needle = query.trim();
    setNearError(null);
    if (needle.length < 3) {
      setNear([]);
      return;
    }
    let cancelled = false;
    // A longer pause than for the words: half a word has no meaning.
    const timer = window.setTimeout(() => {
      api
        .searchByMeaning(needle)
        .then((found) => !cancelled && setNear(found))
        .catch((cause) => {
          if (cancelled) return;
          setNear([]);
          setNearError(errorMessage(cause));
        });
    }, 400);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query]);

  const names = useMemo(
    () =>
      [
        ...new Set(sessions.flatMap((session) => (session.collection ? [session.collection] : []))),
      ].sort((a, b) => a.localeCompare(b, "fr-FR")),
    [sessions],
  );

  const { pinned, collections, days } = useMemo(() => {
    const needle = plain(query.trim());
    const visible = needle
      ? sessions.filter(
          (session) =>
            session.id in hits ||
            plain(`${session.title} ${session.preview} ${session.collection ?? ""}`).includes(
              needle,
            ),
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
  const related = near.flatMap(({ id, snippet }) => {
    const session = sessions.find((item) => item.id === id);
    return session && !listed.includes(session) ? [{ session, snippet }] : [];
  });
  listed.push(...related.map(({ session }) => session));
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
    if (query.trim() && hits[id]) onSelect(id, query.trim());
    else onSelect(id);
  };
  // Follows the list as it is shown, and comes back to the other end.
  useShortcuts({
    tab: ({ shiftKey }) => {
      if (listed.length === 0) return;
      const at = listed.findIndex((session) => session.id === currentId);
      const from = at < 0 && shiftKey ? 0 : at;
      const next = (from + (shiftKey ? -1 : 1) + listed.length) % listed.length;
      unselect();
      anchor.current = listed[next].id;
      onSelect(listed[next].id);
      list.current
        ?.querySelectorAll(".session__open")
        [next]?.scrollIntoView?.({ block: "nearest" });
    },
  });
  const actOnAll = (action: (ids: string[]) => void) => {
    action(chosenIds);
    unselect();
  };

  const row = (session: SessionSummary, snippet = hits[session.id]) => (
    <SessionRow
      key={session.id}
      session={session}
      snippet={query.trim() ? snippet : undefined}
      current={session.id === currentId}
      dropOn={session.id === dropOn}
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
        {group.map((session) => row(session))}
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
          onKeyDown={(event) => {
            if (event.key !== "Escape") return;
            event.preventDefault();
            if (query) setQuery("");
            else event.currentTarget.blur();
          }}
          placeholder="Rechercher"
          aria-label="Rechercher dans les conversations"
        />
        {query && (
          <button
            type="button"
            className="sidebar__clear"
            onClick={() => setQuery("")}
            title="Effacer la recherche"
            aria-label="Effacer la recherche"
          >
            <X size={14} aria-hidden />
          </button>
        )}
      </label>

      <nav
        ref={list}
        className="sidebar__sessions"
        aria-label="Conversations"
        onKeyDown={(event) => {
          if (chosen.length === 0 || event.target instanceof HTMLInputElement) return;
          if (event.key === "Escape") {
            // Not the Escape that stops the agent.
            event.preventDefault();
            unselect();
          }
          if (event.key === "Delete" && !working) onDelete(chosen);
        }}
      >
        {pinned.length === 0 && collections.length === 0 && days.length === 0 && (
          <p className="sidebar__empty">
            {query ? "Aucune conversation ne contient ces mots." : "Aucune conversation."}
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
        {related.length > 0 && (
          <section>
            <h3>Sens proche</h3>
            {related.map(({ session, snippet }) => row(session, snippet))}
          </section>
        )}
        {nearError && (
          <p className="sidebar__empty" role="status" title={nearError}>
            La recherche par le sens n'a pas répondu. Les mots, eux, ont été cherchés.
          </p>
        )}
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
function todayMain(today: TodayUsage | null | undefined): string {
  if (!today) return "Aujourd'hui";
  if (today.tokens === 0) return "Aucun usage aujourd'hui";
  if (today.cost) return `${formatMoney(today.cost.amount, today.cost.currency)} aujourd'hui`;
  return `${formatTokens(today.tokens)} tokens aujourd'hui`;
}
