import { useState } from "react";
import {
  MessageSquarePlus,
  Moon,
  Search,
  Server,
  Settings,
  Sun,
  Trash2,
} from "lucide-react";
import type { ServerStatus, SessionSummary, Theme } from "../types";
import { cn, formatRelative, modelDisplayName } from "../helpers";

interface Props {
  sessions: SessionSummary[];
  currentId: string | null;
  running: boolean;
  server: ServerStatus | null;
  modelName: string;
  apiActive: boolean;
  apiModel: string;
  theme: Theme;
  onNew: () => void;
  onSelect: (id: string) => void;
  onDelete: (id: string) => void;
  onOpenSettings: () => void;
  onOpenServer: () => void;
  onToggleTheme: () => void;
}

function serverText(server: ServerStatus | null): string {
  switch (server?.state) {
    case "running":
      return "Serveur prêt";
    case "starting":
      return "Démarrage…";
    case "error":
      return "Erreur serveur";
    default:
      return "Serveur arrêté";
  }
}

export function Sidebar({
  sessions,
  currentId,
  running,
  server,
  modelName,
  apiActive,
  apiModel,
  onNew,
  onSelect,
  onDelete,
  onOpenSettings,
  onOpenServer,
  theme,
  onToggleTheme,
}: Props) {
  const [query, setQuery] = useState("");
  const needle = query.trim().toLowerCase();
  const visibleSessions = needle
    ? sessions.filter(
        (session) =>
          session.title.toLowerCase().includes(needle) ||
          session.preview.toLowerCase().includes(needle),
      )
    : sessions;

  return (
    <aside className="sidebar">
      <div className="sidebar__brand">
        <img src="/icon.png" alt="" className="brand-icon" />
        <div className="brand-text">
          <div className="brand-name">
            Agion<span className="brand-dot">.</span>
          </div>
          <div className="brand-tag">Assistant local · Olala</div>
        </div>
      </div>

      <button
        type="button"
        className="new-chat"
        onClick={onNew}
        disabled={running}
        title={running ? "Attends la fin de la génération" : "Nouvelle conversation"}
      >
        <MessageSquarePlus size={16} />
        Nouvelle conversation
        <span className="kbd">⌘N</span>
      </button>

      <div className="sidebar__section-title">Conversations</div>
      <div className="session-search">
        <Search size={13} />
        <input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="Rechercher…"
          aria-label="Rechercher une conversation"
        />
      </div>
      <div className="session-list">
        {visibleSessions.length === 0 && (
          <div className="session-empty">Aucune conversation.</div>
        )}
        {visibleSessions.map((session) => (
          <div
            className={cn(
              "session-row",
              session.id === currentId && "is-active",
              running && session.id !== currentId && "is-muted",
            )}
            key={session.id}
          >
            <button
              type="button"
              className="session-item"
              onClick={() => onSelect(session.id)}
              disabled={running && session.id !== currentId}
              title={session.preview || session.title}
            >
              <span className="session-item__title">{session.title}</span>
              <span className="session-item__meta">
                {formatRelative(session.updated_at)} · {session.message_count} msg
              </span>
            </button>
            <button
              type="button"
              className="session-delete"
              title="Supprimer la conversation"
              onClick={() => onDelete(session.id)}
              disabled={running}
            >
              <Trash2 size={13} />
            </button>
          </div>
        ))}
      </div>

      <div className="sidebar__footer">
        <button type="button" className="server-card" onClick={onOpenServer}>
          <span className={cn("status-dot", `is-${apiActive ? "running" : (server?.state ?? "stopped")}`)} />
          <span className="server-card__text">
            <span className="server-card__state">
              {apiActive ? "API configurée" : serverText(server)}
            </span>
            <span className="server-card__model">
              {apiActive ? apiModel : modelDisplayName(modelName)}
            </span>
          </span>
          <Server size={15} className="server-card__icon" />
        </button>
        <div className="sidebar__footer-actions">
          <button type="button" className="settings-button" onClick={onOpenSettings}>
            <Settings size={16} />
            Réglages
          </button>
          <button
            type="button"
            className="theme-toggle"
            onClick={onToggleTheme}
            title={theme === "dark" ? "Passer au thème clair" : "Passer au thème sombre"}
            aria-label={theme === "dark" ? "Activer le thème clair" : "Activer le thème sombre"}
          >
            {theme === "dark" ? <Sun size={16} /> : <Moon size={16} />}
          </button>
        </div>
      </div>
    </aside>
  );
}
