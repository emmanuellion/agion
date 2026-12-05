import { useEffect, useState } from "react";
import { ChevronRight, File, Folder, Undo2, X } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import type { Message, WorkspaceTreeEntry } from "../../lib/types";
import { cn, formatDuration, formatTime } from "../../lib/format";
import type { SidePanelKind } from "./Topbar";

interface Props {
  kind: SidePanelKind;
  messages: Message[];
  /** Changes when the agent may have touched files, to reload the tree. */
  revision: number;
  sessionId: string | null;
  /** Folder of the conversation, to reload the tree when it changes. */
  workspace: string | null;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  onUndo: () => void;
}

export function SidePanel({
  kind,
  messages,
  revision,
  sessionId,
  workspace,
  onClose,
  onOpenPath,
  onUndo,
}: Props) {
  return (
    <aside className="panel" aria-label={kind === "files" ? "Fichiers" : "Historique"}>
      <header className="panel__head">
        <h2>{kind === "files" ? "Espace de travail" : "Historique des actions"}</h2>
        {kind === "files" && (
          <button
            type="button"
            className="icon-button"
            onClick={onUndo}
            title="Annuler la dernière modification de fichier"
            aria-label="Annuler la dernière modification de fichier"
          >
            <Undo2 size={15} aria-hidden />
          </button>
        )}
        <button
          type="button"
          className="icon-button"
          onClick={onClose}
          title="Fermer"
          aria-label="Fermer le panneau"
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      <div className="panel__body">
        {kind === "files" ? (
          <FileTree
            revision={revision}
            sessionId={sessionId}
            workspace={workspace}
            onOpenPath={onOpenPath}
          />
        ) : (
          <ActivityLog messages={messages} />
        )}
      </div>
    </aside>
  );
}

function FileTree({
  revision,
  sessionId,
  workspace,
  onOpenPath,
}: {
  revision: number;
  sessionId: string | null;
  workspace: string | null;
  onOpenPath: (path: string) => void;
}) {
  const [entries, setEntries] = useState<WorkspaceTreeEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .workspaceTree(sessionId, undefined, 3)
      .then((tree) => {
        if (cancelled) return;
        setEntries(tree);
        setError(null);
      })
      .catch((cause) => {
        if (!cancelled) setError(errorMessage(cause));
      });
    return () => {
      cancelled = true;
    };
  }, [revision, sessionId, workspace]);

  if (error) return <p className="panel__note is-error">{error}</p>;
  if (!entries) return <p className="panel__note">Lecture du dossier</p>;
  if (entries.length === 0) {
    return <p className="panel__note">Ce dossier est vide. Les fichiers créés par l'agent apparaîtront ici.</p>;
  }
  return (
    <ul className="tree">
      {entries.map((entry) => (
        <TreeRow key={entry.path} entry={entry} depth={0} onOpenPath={onOpenPath} />
      ))}
    </ul>
  );
}

function TreeRow({
  entry,
  depth,
  onOpenPath,
}: {
  entry: WorkspaceTreeEntry;
  depth: number;
  onOpenPath: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  return (
    <li>
      <button
        type="button"
        className="tree__row"
        style={{ paddingLeft: 8 + depth * 14 }}
        onClick={() => (entry.is_dir ? setOpen((value) => !value) : onOpenPath(entry.path))}
        aria-expanded={entry.is_dir ? open : undefined}
        title={entry.is_dir ? entry.path : `Ouvrir ${entry.path}`}
      >
        <ChevronRight
          size={12}
          className={cn("tree__chevron", open && "is-open", !entry.is_dir && "is-hidden")}
          aria-hidden
        />
        {entry.is_dir ? <Folder size={14} aria-hidden /> : <File size={14} aria-hidden />}
        <span>{entry.name}</span>
      </button>
      {open && entry.children.length > 0 && (
        <ul>
          {entry.children.map((child) => (
            <TreeRow key={child.path} entry={child} depth={depth + 1} onOpenPath={onOpenPath} />
          ))}
        </ul>
      )}
    </li>
  );
}

function ActivityLog({ messages }: { messages: Message[] }) {
  const calls = messages.filter((message) => message.role === "tool");
  if (calls.length === 0) {
    return <p className="panel__note">Les outils appelés dans cette conversation s'afficheront ici.</p>;
  }
  return (
    <ol className="log">
      {calls.map((message) => {
        const meta = message.meta ?? {};
        return (
          <li key={message.id} className={cn(meta.is_error && "is-failed")}>
            <time>{formatTime(message.created_at, true)}</time>
            <span className="log__summary">{meta.summary ?? message.name}</span>
            <span className="log__meta">
              {meta.is_error ? "Échec" : formatDuration(meta.duration_ms ?? 0)}
            </span>
          </li>
        );
      })}
    </ol>
  );
}
