import { useEffect, useState } from "react";
import { ArrowLeft, ChevronRight, ExternalLink, File, Folder, Undo2, X } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import type {
  BackupInfo,
  FilePreview,
  Message,
  SessionCost,
  WorkspaceTreeEntry,
} from "../../lib/types";
import { HistoryList } from "./HistoryList";
import { sessionCostFigure } from "../../lib/usage";
import { Markdown } from "../chat/Markdown";
import {
  cn,
  formatBytes,
  formatDuration,
  formatNumber,
  formatTime,
  plural,
} from "../../lib/format";
import type { SidePanelKind } from "./Topbar";

/** Figures of the conversation, shown above its actions. */
export interface ConversationStats {
  turns: number;
  steps: number;
  /** Totals of the conversation. Every request resends the prompt, so input adds up fast. */
  input: number;
  output: number;
  cached: number;
  /** Speeds of the last run, in tokens per second. Prefill excludes the cache. */
  speed: {
    prefill: number | null;
    decode: number | null;
    estimated: boolean;
  } | null;
  /** Prompt size of the last request against the context budget. */
  context: { tokens: number; budget: number } | null;
}

const compact = new Intl.NumberFormat("fr-FR", {
  notation: "compact",
  maximumFractionDigits: 1,
});

interface Props {
  kind: SidePanelKind;
  messages: Message[];
  stats: ConversationStats | null;
  /** Changes when the agent may have touched files, to reload the tree. */
  revision: number;
  sessionId: string | null;
  /** Folder of the conversation, to reload the tree when it changes. */
  workspace: string | null;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  onUndo: () => void;
  /** Undoes one operation of the history. */
  onUndoBackup: (entry: BackupInfo) => void;
}

const TITLES: Record<SidePanelKind, string> = {
  files: "Espace de travail",
  activity: "Activité",
  history: "Modifications",
};

export function SidePanel({
  kind,
  messages,
  stats,
  revision,
  sessionId,
  workspace,
  onClose,
  onOpenPath,
  onUndo,
  onUndoBackup,
}: Props) {
  // A file of the tree read in place; the panel widens to show it.
  const [previewed, setPreviewed] = useState<string | null>(null);
  useEffect(() => setPreviewed(null), [sessionId, workspace, kind]);

  // What the conversation cost so far: asked again after each step of a run.
  const [cost, setCost] = useState<SessionCost | null>(null);
  const steps = stats?.steps ?? 0;
  useEffect(() => {
    setCost(null);
    if (kind !== "activity" || !sessionId) return;
    let current = true;
    api
      .getSessionCost(sessionId)
      .then((fresh) => current && setCost(fresh))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [kind, sessionId, steps]);

  if (kind === "files" && previewed) {
    return (
      <aside className="panel is-wide" aria-label="Aperçu du fichier">
        <FileView
          path={previewed}
          sessionId={sessionId}
          revision={revision}
          onBack={() => setPreviewed(null)}
          onClose={onClose}
          onOpenPath={onOpenPath}
        />
      </aside>
    );
  }

  return (
    <aside className="panel" aria-label={TITLES[kind]}>
      <header className="panel__head">
        <h2>{TITLES[kind]}</h2>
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
            onOpenPath={setPreviewed}
          />
        ) : kind === "history" ? (
          <HistoryList revision={revision} onUndo={onUndoBackup} />
        ) : (
          <>
            {stats && <Figures stats={stats} cost={cost} />}
            <ActivityLog messages={messages} />
          </>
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
    return (
      <p className="panel__note">
        Ce dossier est vide. Les fichiers créés par l'agent apparaîtront ici.
      </p>
    );
  }
  return (
    <ul className="tree">
      {entries.map((entry) => (
        <TreeRow key={entry.path} entry={entry} depth={0} onOpenPath={onOpenPath} />
      ))}
    </ul>
  );
}

/** One file read in the panel: rendered Markdown, text, or the image itself. */
function FileView({
  path,
  sessionId,
  revision,
  onBack,
  onClose,
  onOpenPath,
}: {
  path: string;
  sessionId: string | null;
  /** Changes when the agent may have touched files: the shown one is read again. */
  revision: number;
  onBack: () => void;
  onClose: () => void;
  onOpenPath: (path: string) => void;
}) {
  const [file, setFile] = useState<FilePreview | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    api
      .previewFile(path, sessionId)
      .then((preview) => !cancelled && setFile(preview))
      .catch((cause) => !cancelled && setError(errorMessage(cause)));
    return () => {
      cancelled = true;
    };
  }, [path, sessionId, revision]);

  const name = file?.name ?? path.split(/[\\/]/).pop() ?? path;
  return (
    <>
      <header className="panel__head">
        <button
          type="button"
          className="icon-button"
          onClick={onBack}
          title="Revenir aux fichiers"
          aria-label="Revenir aux fichiers"
        >
          <ArrowLeft size={15} aria-hidden />
        </button>
        <h2 title={path}>{name}</h2>
        <button
          type="button"
          className="icon-button"
          onClick={() => onOpenPath(path)}
          title="Ouvrir avec son application"
          aria-label="Ouvrir avec son application"
        >
          <ExternalLink size={15} aria-hidden />
        </button>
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
      <div className="panel__body preview">
        {error && <p className="panel__note is-error">{error}</p>}
        {!error && !file && <p className="panel__note">Lecture du fichier</p>}
        {file?.kind === "image" && (
          <img className="preview__image" src={file.content} alt={file.name} />
        )}
        {file?.kind === "markdown" && <Markdown onOpenPath={onOpenPath}>{file.content}</Markdown>}
        {file?.kind === "text" && <pre className="preview__text">{file.content}</pre>}
        {file?.kind === "other" && (
          <div className="panel__note">
            <p>Pas d'aperçu pour ce type de fichier ({formatBytes(file.size)}).</p>
            <button type="button" className="button button--small" onClick={() => onOpenPath(path)}>
              Ouvrir avec son application
            </button>
          </div>
        )}
        {file?.truncated && (
          <p className="panel__note">
            Le début seulement : ouvre le fichier pour le lire en entier.
          </p>
        )}
      </div>
    </>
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
        title={entry.is_dir ? entry.path : `Afficher ${entry.path}`}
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
    return (
      <p className="panel__note">Les outils appelés dans cette conversation s'afficheront ici.</p>
    );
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

function Figures({ stats, cost }: { stats: ConversationStats; cost: SessionCost | null }) {
  type Figure = { term: string; value: string; title?: string };
  const figures: Figure[] = [
    { term: "Échanges", value: `${plural(stats.turns, "tour")}, ${plural(stats.steps, "étape")}` },
  ];
  const { speed, context } = stats;
  if (speed?.prefill != null) {
    figures.push({
      term: "Lecture",
      value: `${speed.estimated ? "~" : ""}${compact.format(Math.round(speed.prefill))} t/s`,
      title: speed.estimated
        ? "Prefill en tokens par seconde, estimé : prompt hors cache divisé par l'attente du premier token, réseau compris."
        : "Prefill en tokens par seconde, mesuré par le serveur, cache exclu.",
    });
  }
  if (speed?.decode != null) {
    figures.push({
      term: "Écriture",
      value: `${compact.format(Math.round(speed.decode))} t/s`,
      title: "Decode en tokens par seconde, dernière réponse.",
    });
  }
  if (stats.input > 0) {
    figures.push(
      {
        term: "Entrée",
        value: compact.format(stats.input),
        title:
          "Tokens envoyés au modèle sur toute la conversation. Chaque étape renvoie le prompt.",
      },
      {
        term: "Sortie",
        value: compact.format(stats.output),
        title: "Tokens écrits par le modèle.",
      },
      {
        term: "Cache",
        value: `${Math.round((stats.cached / stats.input) * 100)} %`,
        title: `${formatNumber(stats.cached)} tokens d'entrée lus depuis le cache.`,
      },
    );
  }
  const spent = sessionCostFigure(cost);
  if (spent) figures.push({ term: "Coût", ...spent });
  if (context) {
    figures.push({
      term: "Contexte",
      value: `${formatNumber(context.tokens)} sur ${formatNumber(context.budget)}`,
      title:
        "Taille du dernier prompt. À partir de 85 % environ, les anciens échanges sont résumés.",
    });
  }
  return (
    <dl className="facts panel__figures">
      {figures.map((figure) => (
        <div key={figure.term} title={figure.title}>
          <dt>{figure.term}</dt>
          <dd>{figure.value}</dd>
        </div>
      ))}
    </dl>
  );
}
