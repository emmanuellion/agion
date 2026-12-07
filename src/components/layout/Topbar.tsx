import { useEffect, useState } from "react";
import { ChevronRight, Folder, FolderTree, History, PanelLeft, Undo2 } from "lucide-react";
import { cn } from "../../lib/format";
import { Menu } from "../ui/Menu";

export type SidePanelKind = "files" | "activity" | "history";

interface Props {
  title: string;
  /** Renaming waits for the run: the run saves its own copy of the session. */
  renameDisabled: boolean;
  onRename: (title: string) => void;
  onToggleSidebar: () => void;
  panel: SidePanelKind | null;
  onPanel: (panel: SidePanelKind | null) => void;
  progress: { step: number; maxSteps: number } | null;
  /** Folder the agent works in for this conversation. */
  workspace: string;
  /** Folders offered in the menu, the settings' default first. */
  workspaces: string[];
  onWorkspaceChange: (path: string) => void;
  onPickWorkspace: () => void;
}

export function Topbar({
  title,
  renameDisabled,
  onRename,
  onToggleSidebar,
  panel,
  onPanel,
  progress,
  workspace,
  workspaces,
  onWorkspaceChange,
  onPickWorkspace,
}: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => setDraft(null), [title]);

  const commit = () => {
    const next = draft?.trim();
    setDraft(null);
    if (next && next !== title) onRename(next);
  };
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

      {/* The folder belongs to the conversation, so it leads its title. */}
      <Menu
        label="Dossier de travail"
        value={workspace}
        items={workspaces.map((path, index) => ({
          id: path,
          label: index === 0 ? "Espace de travail" : folderName(path),
          badge: index === 0 ? "Par défaut" : undefined,
          description: path,
        }))}
        onSelect={onWorkspaceChange}
        disabled={renameDisabled}
        footer={(close) => (
          <button
            type="button"
            className="link"
            onClick={() => {
              close();
              onPickWorkspace();
            }}
          >
            Choisir un autre dossier
          </button>
        )}
      >
        <Folder size={14} aria-hidden />
        <span className="topbar__folder">{folderName(workspace)}</span>
      </Menu>
      <ChevronRight size={14} className="topbar__crumb" aria-hidden />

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
        title="Activité de la conversation"
        aria-label="Activité de la conversation"
      >
        <History size={16} aria-hidden />
      </button>
      <button
        type="button"
        className={cn("icon-button", panel === "history" && "is-on")}
        onClick={() => toggle("history")}
        aria-pressed={panel === "history"}
        title="Historique des modifications de fichiers"
        aria-label="Historique des modifications de fichiers"
      >
        <Undo2 size={16} aria-hidden />
      </button>
    </header>
  );
}

function folderName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}
