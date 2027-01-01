import { X } from "lucide-react";
import type { BackupInfo, Message, SessionCost } from "../../lib/types";
import { FilesPanel } from "./FilesPanel";
import { HistoryList } from "./HistoryList";
import { PullsPanel } from "./PullsPanel";
import { sessionCostFigure } from "../../lib/usage";
import { told } from "../../lib/i18n";
import { useSessionCost } from "../../hooks/useSessionCost";
import { cn, formatDuration, formatNumber, formatTime, plural } from "../../lib/format";
import type { SidePanelKind } from "./Topbar";
import { PanelEdge } from "./PanelEdge";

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

/** The live page has a panel of its own. */
type Kind = Exclude<SidePanelKind, "page">;

interface Props {
  kind: Kind;
  messages: Message[];
  stats: ConversationStats | null;
  /** Changes when the agent may have touched files, to reload the history. */
  revision: number;
  sessionId: string | null;
  /** File to show beside the tree, a new object at each request. */
  opened?: { path: string; sessionId: string | null } | null;
  /** Folder of the conversation, to reload the tree when it changes. */
  workspace: string | null;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  onUndo: () => void;
  /** Sends the remarks written on a file to the agent. */
  onAnnotate: (text: string) => void;
  /** Undoes one operation of the history. */
  onUndoBackup: (entry: BackupInfo) => void;
}

const TITLES: Record<Exclude<Kind, "files" | "pulls">, string> = {
  activity: "Activité",
  history: "Modifications",
};

export function SidePanel({
  kind,
  messages,
  stats,
  revision,
  sessionId,
  opened,
  workspace,
  onClose,
  onOpenPath,
  onUndo,
  onAnnotate,
  onUndoBackup,
}: Props) {
  // What the conversation cost so far: asked again after each step of a run.
  const cost = useSessionCost(kind === "activity" ? sessionId : null, stats?.steps ?? 0);

  if (kind === "files") {
    return (
      <FilesPanel
        // Another folder starts from its own tree.
        key={`${sessionId} ${workspace}`}
        sessionId={sessionId}
        workspace={workspace}
        opened={opened?.sessionId === sessionId ? opened : null}
        onClose={onClose}
        onOpenPath={onOpenPath}
        onUndo={onUndo}
        onAnnotate={onAnnotate}
      />
    );
  }

  if (kind === "pulls") {
    return (
      <PullsPanel
        key={`${sessionId} ${workspace}`}
        sessionId={sessionId}
        onClose={onClose}
        onOpenPath={onOpenPath}
        onAnnotate={onAnnotate}
      />
    );
  }

  return (
    <aside className="panel" aria-label={TITLES[kind]}>
      <PanelEdge kind="narrow" />
      <header className="panel__head">
        <h2>{TITLES[kind]}</h2>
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
        {kind === "history" ? (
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

function ActivityLog({ messages }: { messages: Message[] }) {
  const calls = messages.filter((message) => message.role === "tool");
  if (calls.length === 0) {
    return (
      <p className="panel__note">Les tools appelés dans cette conversation s'afficheront ici.</p>
    );
  }
  return (
    <ol className="log">
      {calls.map((message) => {
        const meta = message.meta ?? {};
        return (
          <li key={message.id} className={cn(meta.is_error && "is-failed")}>
            <time>{formatTime(message.created_at, true)}</time>
            <span className="log__summary">{meta.summary ? told(meta.summary) : message.name}</span>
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
        title: "Tokens envoyés au model sur toute la conversation. Chaque étape renvoie le prompt.",
      },
      {
        term: "Sortie",
        value: compact.format(stats.output),
        title: "Tokens écrits par le model.",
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
      term: "Context",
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
