import type { Config, Session, SessionSummary, SettingsTab } from "../../lib/types";
import { shortcut } from "../../lib/format";
import type { SidePanelKind } from "../layout/Topbar";
import type { PaletteAction } from "./CommandPalette";

export const RESUME_AGENT = "Reprendre une session Claude Code, Codex…";

interface Options {
  config: Config;
  session: Session | null;
  sessions: SessionSummary[];
  currentId: string | null;
  running: boolean;
  hasMessages: boolean;
  /** Whether the conversation shows its terminal. */
  terminal: boolean;
  sidebarHidden: boolean;
  newChat: (free: boolean) => void;
  resumeAgent: () => void;
  compare: () => void;
  applyConfig: (change: (current: Config) => Config) => unknown;
  duplicate: () => void;
  toggleWorktree: () => void;
  undo: () => void;
  openWorkspace: () => void;
  toggleTerminal: () => void;
  toggleSidebar: () => void;
  showShortcuts: () => void;
  setPanel: (panel: SidePanelKind) => void;
  setSettingsTab: (tab: SettingsTab) => void;
  openServer: () => void;
  selectSession: (id: string) => void;
}

/** What the command palette offers, given the conversation with the focus. */
export function paletteActions({
  config,
  session,
  sessions,
  currentId,
  running,
  hasMessages,
  terminal,
  sidebarHidden,
  newChat,
  resumeAgent,
  compare,
  applyConfig,
  duplicate,
  toggleWorktree,
  undo,
  openWorkspace,
  toggleTerminal,
  toggleSidebar,
  showShortcuts,
  setPanel,
  setSettingsTab,
  openServer,
  selectSession,
}: Options): PaletteAction[] {
  // Grouped in the order they show; conversations appear only once something is typed.
  return [
    {
      id: "new",
      group: "Conversation",
      label: "Travailler dans un dossier",
      hint: shortcut("N"),
      run: () => newChat(false),
    },
    {
      id: "new-chat",
      group: "Conversation",
      label: "Discuter librement, sans dossier",
      run: () => newChat(true),
    },
    {
      id: "agents",
      group: "Conversation",
      label: RESUME_AGENT,
      run: resumeAgent,
    },
    {
      id: "compare",
      group: "Conversation",
      label: "Comparer des models sur une même demande",
      run: compare,
    },
    // A run keeps the settings it started with: switching plan mode mid-run would only look applied.
    ...(running
      ? []
      : [
          {
            id: "plan",
            group: "Conversation",
            label: config.agent.plan_mode ? "Quitter le plan mode" : "Passer en plan mode",
            run: () =>
              applyConfig((current) => ({
                ...current,
                agent: { ...current.agent, plan_mode: !current.agent.plan_mode },
              })),
          },
        ]),
    ...(currentId && !running && hasMessages
      ? [
          {
            id: "duplicate",
            group: "Conversation",
            label: "Dupliquer la conversation",
            run: () => duplicate(),
          },
        ]
      : []),
    ...(currentId && session && !session.chat && !running
      ? [
          {
            id: "worktree",
            group: "Conversation",
            label: session.worktree ? "Quitter la copie git" : "Travailler dans une copie git",
            run: toggleWorktree,
          },
        ]
      : []),
    {
      id: "undo",
      group: "Conversation",
      label: "Annuler la dernière modification de fichier",
      run: () => undo(),
    },
    ...(session?.chat
      ? []
      : [
          {
            id: "workspace",
            group: "Conversation",
            label: "Ouvrir le dossier de travail",
            run: openWorkspace,
          },
        ]),
    ...(currentId
      ? [
          {
            id: "terminal",
            group: "Affichage",
            label: terminal ? "Masquer le terminal" : "Ouvrir un terminal",
            hint: shortcut("J"),
            run: toggleTerminal,
          },
        ]
      : []),
    {
      id: "files",
      group: "Affichage",
      label: "Afficher les fichiers du dossier",
      run: () => setPanel("files"),
    },
    {
      id: "activity",
      group: "Affichage",
      label: "Afficher l'activité de la conversation",
      run: () => setPanel("activity"),
    },
    {
      id: "page",
      group: "Affichage",
      label: "Afficher l'aperçu en direct",
      run: () => setPanel("page"),
    },
    {
      id: "history",
      group: "Affichage",
      label: "Afficher l'historique des modifications de fichiers",
      run: () => setPanel("history"),
    },
    ...(session?.chat
      ? []
      : [
          {
            id: "pulls",
            group: "Affichage",
            label: "Afficher les pull requests",
            run: () => setPanel("pulls"),
          },
        ]),
    {
      id: "sidebar",
      group: "Affichage",
      label: sidebarHidden ? "Afficher les conversations" : "Masquer les conversations",
      hint: shortcut("B"),
      run: () => toggleSidebar(),
    },
    {
      id: "shortcuts",
      group: "Affichage",
      label: "Voir les raccourcis clavier",
      hint: shortcut("/"),
      run: () => showShortcuts(),
    },
    ...(["system", "light", "dark"] as const).map((theme) => ({
      id: `theme-${theme}`,
      group: "Affichage",
      label: `Thème ${theme === "system" ? "du système" : theme === "light" ? "clair" : "sombre"}`,
      hint: config.ui.theme === theme ? "Actuel" : undefined,
      run: () => applyConfig((current) => ({ ...current, ui: { ...current.ui, theme } })),
    })),
    {
      id: "settings",
      group: "Réglages",
      label: "Ouvrir les réglages",
      hint: shortcut(","),
      run: () => setSettingsTab("models"),
    },
    {
      id: "usage",
      group: "Réglages",
      label: "Voir le bilan d'usage",
      run: () => setSettingsTab("usage"),
    },
    {
      id: "tools",
      group: "Réglages",
      label: "Choisir les tools de l'agent",
      run: () => setSettingsTab("tools"),
    },
    {
      id: "server",
      group: "Réglages",
      label: "Ouvrir le serveur local",
      run: openServer,
    },
    ...sessions
      .filter((item) => item.id !== currentId)
      .map((item) => ({
        id: `session-${item.id}`,
        group: "Conversations",
        label: item.title,
        searchOnly: true,
        run: () => selectSession(item.id),
      })),
  ];
}
