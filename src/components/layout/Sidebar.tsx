import { useMemo, useState } from "react";
import { Search, Settings, SquarePen, Trash2 } from "lucide-react";
import type { ServerStatus, SessionSummary } from "../../lib/types";
import { cn, dayBucket } from "../../lib/format";

interface Props {
  sessions: SessionSummary[];
  currentId: string | null;
  running: boolean;
  /** Null when a remote API is used: there is no local server to report on. */
  server: ServerStatus | null;
  modelName: string;
  onNew: () => void;
  onSelect: (id: string) => void;
  onDelete: (session: SessionSummary) => void;
  onOpenSettings: () => void;
  onOpenServer: () => void;
}

const SERVER_LABELS: Record<string, string> = {
  running: "Modèle local prêt",
  starting: "Chargement du modèle",
  error: "Erreur du serveur local",
  stopped: "Serveur local arrêté",
};

export function Sidebar({
  sessions,
  currentId,
  running,
  server,
  modelName,
  onNew,
  onSelect,
  onDelete,
  onOpenSettings,
  onOpenServer,
}: Props) {
  const [query, setQuery] = useState("");

  const groups = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const visible = needle
      ? sessions.filter((session) =>
          `${session.title} ${session.preview}`.toLowerCase().includes(needle),
        )
      : sessions;
    const buckets = new Map<string, SessionSummary[]>();
    for (const session of visible) {
      const bucket = dayBucket(session.updated_at);
      buckets.set(bucket, [...(buckets.get(bucket) ?? []), session]);
    }
    return [...buckets];
  }, [sessions, query]);

  const state = server?.state ?? "running";

  return (
    <aside className="sidebar">
      <div className="sidebar__top">
        <span className="sidebar__name">
          <img src="/icon.png" alt="" />
          Agion
        </span>
        <button
          type="button"
          className="icon-button"
          onClick={onNew}
          disabled={running}
          title="Nouvelle conversation (⌘N)"
          aria-label="Nouvelle conversation"
        >
          <SquarePen size={16} aria-hidden />
        </button>
      </div>

      <label className="sidebar__search">
        <Search size={14} aria-hidden />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Rechercher"
          aria-label="Rechercher une conversation"
        />
      </label>

      <nav className="sidebar__sessions" aria-label="Conversations">
        {groups.length === 0 && (
          <p className="sidebar__empty">
            {query ? "Aucune conversation ne correspond." : "Aucune conversation."}
          </p>
        )}
        {groups.map(([bucket, items]) => (
          <section key={bucket}>
            <h3>{bucket}</h3>
            {items.map((session) => (
              <div
                key={session.id}
                className={cn("session", session.id === currentId && "is-current")}
              >
                <button
                  type="button"
                  className="session__open"
                  onClick={() => onSelect(session.id)}
                  disabled={running && session.id !== currentId}
                  title={session.preview || session.title}
                  aria-current={session.id === currentId}
                >
                  {session.title}
                </button>
                <button
                  type="button"
                  className="session__delete"
                  onClick={() => onDelete(session)}
                  disabled={running}
                  title="Supprimer la conversation"
                  aria-label={`Supprimer « ${session.title} »`}
                >
                  <Trash2 size={13} aria-hidden />
                </button>
              </div>
            ))}
          </section>
        ))}
      </nav>

      <div className="sidebar__bottom">
        <button
          type="button"
          className="sidebar__status"
          onClick={server ? onOpenServer : onOpenSettings}
          title={server ? "Ouvrir le serveur local" : "Ouvrir les réglages du modèle"}
        >
          <span className={cn("dot", `is-${state}`)} aria-hidden />
          <span className="sidebar__status-text">
            <span>{server ? (SERVER_LABELS[state] ?? SERVER_LABELS.stopped) : "API distante"}</span>
            <span className="sidebar__model">{modelName}</span>
          </span>
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={onOpenSettings}
          title="Réglages (⌘,)"
          aria-label="Réglages"
        >
          <Settings size={16} aria-hidden />
        </button>
      </div>
    </aside>
  );
}
