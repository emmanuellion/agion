import { useEffect, useState, type ReactNode } from "react";
import {
  AppWindow,
  ChevronRight,
  Folder,
  FolderTree,
  GitBranch,
  GitPullRequest,
  History,
  MessageCircle,
  PanelLeft,
  SquareTerminal,
  Undo2,
  X,
} from "lucide-react";
import { cn, shortcut } from "../../lib/format";
import { Menu } from "../ui/Menu";

export type SidePanelKind = "files" | "activity" | "history" | "pulls" | "page";

interface Props {
  title: string;
  /** Renaming waits for the run: the run saves its own copy of the session. */
  renameDisabled: boolean;
  onRename: (title: string) => void;
  /** Given to the first of the conversations side by side. */
  onToggleSidebar?: () => void;
  panel: SidePanelKind | null;
  /** Given to the last of them: the panel opens on the right. */
  onPanel?: (panel: SidePanelKind | null) => void;
  /** The conversation has a page to show live. */
  hasPage?: boolean;
  /** Shows or hides the terminal of the conversation. */
  onTerminal?: () => void;
  terminal?: boolean;
  /** Given when conversations are side by side. */
  onSeparate?: () => void;
  progress: { step: number; maxSteps: number } | null;
  /** A free talk has no folder to choose. */
  chat?: boolean;
  /** Folder the agent works in for this conversation. */
  workspace: string;
  /** Folders offered in the menu, the settings' default first. */
  workspaces: string[];
  onWorkspaceChange: (path: string) => void;
  onPickWorkspace: () => void;
  /** Branch of its own copy of the repository, when it has one. */
  branch?: string | null;
  /** Gives the conversation such a copy, or takes it back to the folder. */
  onWorktree?: () => void;
  /** Built-in plugins that show here. */
  children?: ReactNode;
}

export function Topbar({
  title,
  renameDisabled,
  onRename,
  onToggleSidebar,
  panel,
  onPanel,
  hasPage = false,
  onTerminal,
  terminal = false,
  onSeparate,
  progress,
  chat = false,
  workspace,
  workspaces,
  onWorkspaceChange,
  onPickWorkspace,
  branch = null,
  onWorktree,
  children,
}: Props) {
  const [draft, setDraft] = useState<string | null>(null);
  useEffect(() => setDraft(null), [title]);

  const commit = () => {
    const next = draft?.trim();
    setDraft(null);
    if (next && next !== title) onRename(next);
  };
  const panels = [
    ...(hasPage || panel === "page" ? ([["page", "Aperçu en direct", AppWindow]] as const) : []),
    ["files", "Fichiers du workspace", FolderTree],
    ["activity", "Activité de la conversation", History],
    ["history", "Historique des modifications de fichiers", Undo2],
    ...(chat ? [] : ([["pulls", "Pull requests", GitPullRequest]] as const)),
  ] as const;

  return (
    <header className="topbar">
      {onToggleSidebar && (
        <button
          type="button"
          className="icon-button"
          onClick={onToggleSidebar}
          title="Afficher ou masquer les conversations"
          aria-label="Afficher ou masquer les conversations"
        >
          <PanelLeft size={16} aria-hidden />
        </button>
      )}

      {/* The folder belongs to the conversation, so it leads its title. */}
      {chat ? (
        <span className="topbar__chat">
          <MessageCircle size={14} aria-hidden />
          Discussion
        </span>
      ) : (
        <Menu
          label="Dossier de travail"
          value={workspace}
          items={workspaces.map((path, index) => ({
            id: path,
            label: index === 0 ? "Workspace" : folderName(path),
            badge: index === 0 ? "Par défaut" : undefined,
            description: path,
          }))}
          onSelect={onWorkspaceChange}
          disabled={renameDisabled}
          footer={(close) => (
            <>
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
              {onWorktree && (
                <button
                  type="button"
                  className="link"
                  onClick={() => {
                    close();
                    onWorktree();
                  }}
                  title={
                    branch
                      ? `Les commits restent sur la branche ${branch}`
                      : "Un dossier et une branche à part (git worktree) : plusieurs conversations travaillent sur le projet sans se gêner"
                  }
                >
                  {branch ? "Quitter la copie git" : "Travailler dans une copie git"}
                </button>
              )}
            </>
          )}
        >
          <Folder size={14} aria-hidden />
          <span className="topbar__folder">{folderName(workspace)}</span>
          {branch && (
            <span className="topbar__branch" title="Cette conversation a sa propre copie du projet">
              <GitBranch size={12} aria-hidden />
              {branch}
            </span>
          )}
        </Menu>
      )}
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
      {children}
      {onTerminal && (
        <button
          type="button"
          className={cn("icon-button", terminal && "is-on")}
          onClick={onTerminal}
          aria-pressed={terminal}
          title={`Terminal dans le dossier de la conversation (${shortcut("J")})`}
          aria-label="Terminal"
        >
          <SquareTerminal size={16} aria-hidden />
        </button>
      )}
      {onPanel &&
        panels.map(([kind, label, Icon]) => (
          <button
            key={kind}
            type="button"
            className={cn("icon-button", panel === kind && "is-on")}
            onClick={() => onPanel(panel === kind ? null : kind)}
            aria-pressed={panel === kind}
            title={label}
            aria-label={label}
          >
            <Icon size={16} aria-hidden />
          </button>
        ))}
      {onSeparate && (
        <button
          type="button"
          className="icon-button"
          onClick={onSeparate}
          title="Séparer : fermer celle-ci et garder les autres"
          aria-label={`Séparer et fermer « ${title} »`}
        >
          <X size={16} aria-hidden />
        </button>
      )}
    </header>
  );
}

function folderName(path: string) {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}
