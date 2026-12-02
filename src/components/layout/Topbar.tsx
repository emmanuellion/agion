import { useEffect, useState } from "react";
import { FolderTree, History, PanelLeft } from "lucide-react";
import { cn, formatNumber } from "../../lib/format";

export type SidePanelKind = "files" | "activity";

interface Props {
  title: string;
  /** Renaming waits for the run: the run saves its own copy of the session. */
  renameDisabled: boolean;
  onRename: (title: string) => void;
  onToggleSidebar: () => void;
  panel: SidePanelKind | null;
  onPanel: (panel: SidePanelKind | null) => void;
  context: { tokens: number; budget: number } | null;
  progress: { step: number; maxSteps: number } | null;
}

export function Topbar({
  title,
  renameDisabled,
  onRename,
  onToggleSidebar,
  panel,
  onPanel,
  context,
  progress,
}: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => setDraft(null), [title]);

  const commit = () => {
    const next = draft?.trim();
    setDraft(null);
    if (next && next !== title) onRename(next);
  };
  const used = context ? Math.min(1, context.tokens / context.budget) : 0;
  const toggle = (kind: SidePanelKind) => onPanel(panel === kind ? null : kind);

  return (
    <header className="topbar">
      <button
        type="button"
        className="icon-button"
        onClick={onToggleSidebar}
        title="Afficher ou masquer les conversations"
        aria-label="Afficher ou masquer les conversations"
      >
        <PanelLeft size={16} aria-hidden />
      </button>

      {draft === null ? (
        <button
          type="button"
          className="topbar__title"
          onClick={() => setDraft(title)}
          disabled={renameDisabled}
          title={renameDisabled ? title : "Renommer la conversation"}
        >
          {title}
        </button>
      ) : (
        <input
          className="topbar__rename"
          value={draft}
          autoFocus
          maxLength={80}
          aria-label="Titre de la conversation"
          onChange={(event) => setDraft(event.target.value)}
          onFocus={(event) => event.target.select()}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") commit();
            if (event.key === "Escape") setDraft(null);
          }}
        />
      )}

      <span className="topbar__spacer" />

      {progress && (
        <span className="topbar__meta">
          Étape {progress.step} sur {progress.maxSteps}
        </span>
      )}
      {context && (
        <span
          className={cn("meter", used > 0.72 && "is-high")}
          title={`Contexte : ${formatNumber(context.tokens)} tokens sur ${formatNumber(context.budget)}. Au-delà de 72 %, les anciens échanges sont résumés.`}
        >
          <span className="meter__track" aria-hidden>
            <span style={{ transform: `scaleX(${used})` }} />
          </span>
          {Math.round(used * 100)} %
        </span>
      )}
      <button
        type="button"
        className={cn("icon-button", panel === "files" && "is-on")}
        onClick={() => toggle("files")}
        aria-pressed={panel === "files"}
        title="Fichiers de l'espace de travail"
        aria-label="Fichiers de l'espace de travail"
      >
        <FolderTree size={16} aria-hidden />
      </button>
      <button
        type="button"
        className={cn("icon-button", panel === "activity" && "is-on")}
        onClick={() => toggle("activity")}
        aria-pressed={panel === "activity"}
        title="Historique des actions"
        aria-label="Historique des actions"
      >
        <History size={16} aria-hidden />
      </button>
    </header>
  );
}
