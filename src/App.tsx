import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  AppInfo,
  Config,
  ModelCandidate,
  ServerStatus,
  Session,
  SessionSummary,
  SettingsTab,
} from "./lib/types";
import { api, errorMessage } from "./lib/api";
import { activeModelName, activeProfile, cn } from "./lib/format";
import { useAgentRun } from "./hooks/useAgentRun";
import { useApiModels } from "./hooks/useApiModels";
import { useTheme } from "./hooks/useTheme";
import { useToasts } from "./hooks/useToasts";
import { Composer, type ConversationStats, type ModelChoice } from "./components/chat/Composer";
import { EmptyState, Starters } from "./components/chat/EmptyState";
import { PlanPanel } from "./components/chat/PlanPanel";
import { Thread } from "./components/chat/Thread";
import { Sidebar } from "./components/layout/Sidebar";
import { SidePanel } from "./components/layout/SidePanel";
import { Topbar, type SidePanelKind } from "./components/layout/Topbar";
import { ApprovalDialog } from "./components/overlays/ApprovalDialog";
import { CommandPalette, type PaletteAction } from "./components/overlays/CommandPalette";
import { Onboarding } from "./components/overlays/Onboarding";
import { ServerPanel } from "./components/overlays/ServerPanel";
import { ToastStack } from "./components/overlays/Toast";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { ConfirmDialog, type Confirmation } from "./components/ui/ConfirmDialog";

export default function App() {
  const [config, setConfig] = useState<Config | null>(null);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [server, setServer] = useState<ServerStatus | null>(null);
  const [models, setModels] = useState<ModelCandidate[]>([]);
  const [fatal, setFatal] = useState<string | null>(null);

  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const [serverOpen, setServerOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [onboardingSkipped, setOnboardingSkipped] = useState(false);
  const [sidebarHidden, setSidebarHidden] = useState(false);
  const [panel, setPanel] = useState<SidePanelKind | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [revision, setRevision] = useState(0);

  const { toasts, push: toast, dismiss: dismissToast } = useToasts();
  const refreshSessions = useCallback(() => {
    setRevision((value) => value + 1);
    void api.listSessions().then(setSessions).catch(() => undefined);
  }, []);
  const run = useAgentRun(toast, refreshSessions);
  const { session, running, show } = run;
  const currentId = session?.id ?? null;
  const turns = run.messages.filter((message) => message.role === "user").length;
  const stats: ConversationStats | null =
    turns > 0
      ? {
          turns,
          steps: run.messages.filter((message) => message.role === "assistant").length,
          input: session?.usage.prompt_tokens ?? 0,
          output: session?.usage.completion_tokens ?? 0,
          cached: session?.usage.cached_tokens ?? 0,
          speed: run.speed,
          context: run.context,
        }
      : null;

  useTheme(config?.ui.theme ?? "system");
  const apiModels = useApiModels(config?.model.profiles ?? []);

  const openSession = useCallback(async (id: string) => show(await api.getSession(id)), [show]);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [cfg, info, status, detected, list] = await Promise.all([
          api.getConfig(),
          api.getAppInfo(),
          api.serverStatus(),
          api.listModels(),
          api.listSessions(),
        ]);
        if (cancelled) return;
        setConfig(cfg);
        setAppInfo(info);
        setServer(status);
        setModels(detected);
        if (list.length > 0) {
          setSessions(list);
          await openSession(list[0].id);
        } else {
          show(await api.createSession());
          setSessions(await api.listSessions());
        }
      } catch (cause) {
        if (!cancelled) setFatal(errorMessage(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [openSession, show]);

  // Server events are the fast path, the poll catches a missed one.
  useEffect(() => {
    const subscription = listen<ServerStatus>("agion://server", (event) => setServer(event.payload));
    const poll = window.setInterval(() => {
      void api.serverStatus().then(setServer).catch(() => undefined);
    }, 4000);
    return () => {
      void subscription.then((unlisten) => unlisten());
      window.clearInterval(poll);
    };
  }, []);

  /** Saves a change made outside the settings dialog, and undoes it on failure. */
  const applyConfig = useCallback(
    async (change: (current: Config) => Config) => {
      if (!config) return;
      const next = change(config);
      setConfig(next);
      try {
        setConfig(await api.saveConfig(next));
      } catch (cause) {
        setConfig(config);
        toast("error", errorMessage(cause));
      }
    },
    [config, toast],
  );

  const saveSettings = useCallback(
    async (next: Config) => {
      const saved = await api.saveConfig(next);
      const serverChanged =
        saved.model_path !== config?.model_path ||
        JSON.stringify(saved.server) !== JSON.stringify(config?.server);
      setConfig(saved);
      void api.getAppInfo().then(setAppInfo);
      void api.listModels().then(setModels);
      // The settings dialog stays open and shows both messages itself.
      return { config: saved, restart: serverChanged && server?.state === "running" };
    },
    [config, server?.state],
  );

  const selectModel = useCallback(
    (choice: ModelChoice | null) =>
      applyConfig((current) => {
        if (!choice) return { ...current, model: { ...current.model, provider: "local" } };
        return {
          ...current,
          model: {
            provider: "api",
            active_profile: choice.profile,
            profiles: current.model.profiles.map((profile) =>
              profile.id === choice.profile
                ? {
                    ...profile,
                    model: choice.model,
                    context_window: choice.contextWindow ?? profile.context_window,
                  }
                : profile,
            ),
          },
        };
      }),
    [applyConfig],
  );

  const newChat = useCallback(async () => {
    if (running) return;
    try {
      // A new conversation stays in the folder of the one on screen.
      let created = await api.createSession();
      if (session?.workspace) created = await api.setSessionWorkspace(created.id, session.workspace);
      show(created);
      setSessions(await api.listSessions());
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  }, [running, session?.workspace, show, toast]);

  const selectSession = useCallback(
    (id: string) => {
      if (id !== currentId) {
        openSession(id).catch((cause) => toast("error", errorMessage(cause)));
      }
    },
    [currentId, openSession, toast],
  );

  const deleteSession = useCallback(
    async (id: string) => {
      try {
        await api.deleteSession(id);
        const list = await api.listSessions();
        if (list.length === 0) {
          show(await api.createSession());
          setSessions(await api.listSessions());
          return;
        }
        setSessions(list);
        if (id === currentId) await openSession(list[0].id);
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, openSession, show, toast],
  );

  const rename = useCallback(
    async (title: string) => {
      if (!currentId) return;
      try {
        run.setSession(await api.renameSession(currentId, title));
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, run, toast],
  );

  // The settings' folder, then the folders of the latest conversations.
  const workspaces = useMemo(() => {
    const own = sessions.flatMap((item) => (item.workspace ? [item.workspace] : []));
    return [...new Set([config?.agent.workspace ?? "", ...own])].filter(Boolean).slice(0, 9);
  }, [sessions, config?.agent.workspace]);

  const changeWorkspace = useCallback(
    async (path: string) => {
      if (!currentId) return;
      try {
        // The settings' folder is stored as no choice, so it follows the settings.
        const own = path === config?.agent.workspace ? null : path;
        run.setSession(await api.setSessionWorkspace(currentId, own));
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, config?.agent.workspace, run, toast],
  );

  const pickWorkspace = useCallback(async () => {
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked === "string") await changeWorkspace(picked);
  }, [changeWorkspace]);

  const editSessions = useCallback(
    async (change: Promise<Session | void>) => {
      try {
        const updated = await change;
        if (updated && updated.id === currentId) run.setSession(updated);
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, run, toast],
  );

  const openPath = useCallback(
    async (path: string) => {
      try {
        const info = await api.localPathInfo(path, currentId);
        if (!info.dangerous) {
          await api.openLocalPath(path, currentId);
          return;
        }
        setConfirmation({
          title: `Ouvrir « ${info.name} » ?`,
          body: "Ce type de fichier peut exécuter du code. Ouvre-le seulement si tu as confiance dans son contenu.",
          confirmLabel: "Ouvrir le fichier",
          danger: true,
          onConfirm: () =>
            void api
              .openLocalPath(path, currentId, true)
              .catch((cause) => toast("error", errorMessage(cause))),
        });
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, toast],
  );

  const undo = useCallback(async () => {
    try {
      toast("success", await api.undoLast());
      setRevision((value) => value + 1);
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  }, [toast]);

  const startServer = useCallback(() => {
    api.serverStart().catch((cause) => {
      toast("error", errorMessage(cause));
      setServerOpen(true);
    });
  }, [toast]);

  const send = () => {
    if (!currentId) return;
    const text = (drafts[currentId] ?? "").trim();
    if (!text) return;
    setDrafts((previous) => ({ ...previous, [currentId]: "" }));
    void run.send(text).then((sent) => {
      // Refused before it was stored: give the text back unless a new one was typed.
      if (!sent) setDrafts((previous) => (previous[currentId] ? previous : { ...previous, [currentId]: text }));
    });
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey)) return;
      const key = event.key.toLowerCase();
      if (key === "k") setPaletteOpen((value) => !value);
      else if (key === "n") void newChat();
      else if (key === ",") setSettingsTab("models");
      else if (key === "b") setSidebarHidden((value) => !value);
      else return;
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [newChat]);

  const usesApi = config?.model.provider === "api";
  const profile = config ? activeProfile(config) : undefined;
  const missingModel = usesApi
    ? !(profile?.base_url && profile.model)
    : !config?.model_path || appInfo?.model?.exists === false;

  /** Reason the composer cannot send, or null when everything is ready. */
  const blocked = useMemo(() => {
    if (missingModel) {
      return usesApi
        ? "Complète le profil API dans les réglages pour écrire"
        : "Choisis un modèle dans les réglages pour écrire";
    }
    if (usesApi || server?.state === "running") return null;
    return server?.state === "starting"
      ? "Le modèle charge, encore un instant"
      : "Démarre le serveur local pour écrire";
  }, [missingModel, usesApi, server?.state]);

  if (!config) {
    return (
      <div className="splash" role={fatal ? "alert" : "status"}>
        {fatal ? (
          <>
            <strong>Agion n'a pas pu démarrer.</strong>
            <span>{fatal}</span>
          </>
        ) : (
          <span className="spinner" aria-label="Chargement" />
        )}
      </div>
    );
  }

  const notice = missingModel
    ? {
        text: usesApi
          ? "Le profil API est incomplet : il manque l'adresse ou le modèle."
          : "Aucun modèle local n'est sélectionné.",
        action: "Ouvrir les réglages",
        run: () => setSettingsTab("models"),
      }
    : !usesApi && server?.state === "error"
      ? {
          text: "Le serveur local s'est arrêté sur une erreur.",
          action: "Voir le détail",
          run: () => setServerOpen(true),
        }
      : !usesApi && server?.state === "stopped"
        ? { text: "Le serveur local est arrêté.", action: "Démarrer le serveur", run: startServer }
        : null;

  const actions: PaletteAction[] = [
    { id: "new", label: "Nouvelle conversation", hint: "⌘N", run: () => void newChat() },
    { id: "settings", label: "Ouvrir les réglages", hint: "⌘,", run: () => setSettingsTab("models") },
    {
      id: "sidebar",
      label: sidebarHidden ? "Afficher les conversations" : "Masquer les conversations",
      hint: "⌘B",
      run: () => setSidebarHidden((value) => !value),
    },
    { id: "files", label: "Afficher les fichiers de l'espace de travail", run: () => setPanel("files") },
    { id: "activity", label: "Afficher l'historique des actions", run: () => setPanel("activity") },
    {
      id: "plan",
      label: config.agent.plan_mode ? "Quitter le mode plan" : "Passer en mode plan",
      run: () =>
        void applyConfig((current) => ({
          ...current,
          agent: { ...current.agent, plan_mode: !current.agent.plan_mode },
        })),
    },
    { id: "undo", label: "Annuler la dernière modification de fichier", run: () => void undo() },
    {
      id: "workspace",
      label: "Ouvrir le dossier de l'espace de travail",
      run: () => void openPath(config.agent.workspace),
    },
    { id: "server", label: "Ouvrir le serveur local", run: () => setServerOpen(true) },
    { id: "tools", label: "Choisir les outils de l'agent", run: () => setSettingsTab("tools") },
    ...(["system", "light", "dark"] as const).map((theme) => ({
      id: `theme-${theme}`,
      label: `Thème ${theme === "system" ? "du système" : theme === "light" ? "clair" : "sombre"}`,
      hint: config.ui.theme === theme ? "Actuel" : undefined,
      run: () => void applyConfig((current) => ({ ...current, ui: { ...current.ui, theme } })),
    })),
  ];

  return (
    <div
      className={cn("app", sidebarHidden && "is-sidebar-hidden", panel && "has-panel")}
      data-width={config.ui.chat_width}
    >
      <Sidebar
        sessions={sessions}
        currentId={currentId}
        running={running}
        server={usesApi ? null : server}
        modelName={activeModelName(config)}
        serviceName={usesApi ? (activeProfile(config)?.name ?? null) : null}
        onNew={() => void newChat()}
        onSelect={selectSession}
        onDelete={(target) =>
          setConfirmation({
            title: "Supprimer cette conversation ?",
            body: `« ${target.title} » sera supprimée définitivement. Les fichiers créés par l'agent restent en place.`,
            confirmLabel: "Supprimer la conversation",
            danger: true,
            onConfirm: () => void deleteSession(target.id),
          })
        }
        onRename={(id, title) => void editSessions(api.renameSession(id, title))}
        onMove={(id, collection) => void editSessions(api.setSessionCollection(id, collection))}
        onRenameCollection={(from, to) => void editSessions(api.renameCollection(from, to))}
        onOpenSettings={() => setSettingsTab("models")}
        onOpenServer={() => setServerOpen(true)}
      />

      {/* An empty conversation centres the greeting and the composer. */}
      <main className={cn("main", run.messages.length === 0 && !running && !run.error && "is-empty")}>
        <Topbar
          title={session?.title ?? "Agion"}
          renameDisabled={running}
          onRename={(title) => void rename(title)}
          onToggleSidebar={() => setSidebarHidden((value) => !value)}
          panel={panel}
          onPanel={setPanel}
          progress={running ? run.progress : null}
        />

        {notice && (
          <div className="notice notice--bar" role="status">
            <span>{notice.text}</span>
            <button type="button" className="button button--small" onClick={notice.run}>
              {notice.action}
            </button>
          </div>
        )}

        <Thread
          sessionId={currentId}
          messages={run.messages}
          live={run.live}
          running={running}
          activity={run.activity}
          error={run.error}
          onOpenPath={(path) => void openPath(path)}
          onRegenerate={() => void run.regenerate()}
          onDismissError={() => run.setError(null)}
          empty={
            <EmptyState workspace={config.agent.workspace} />
          }
        />

        <PlanPanel messages={run.messages} running={running} />
        <Composer
          value={currentId ? (drafts[currentId] ?? "") : ""}
          onChange={(text) =>
            currentId && setDrafts((previous) => ({ ...previous, [currentId]: text }))
          }
          onSend={send}
          onStop={() => void run.stop()}
          running={running}
          blocked={blocked}
          config={config}
          onAgentChange={(patch) =>
            void applyConfig((current) => ({ ...current, agent: { ...current.agent, ...patch } }))
          }
          apiModels={apiModels}
          onModelChange={(choice) => void selectModel(choice)}
          onOpenSettings={setSettingsTab}
          stats={stats}
          workspace={session?.workspace ?? config.agent.workspace}
          workspaces={workspaces}
          onWorkspaceChange={(path) => void changeWorkspace(path)}
          onPickWorkspace={() => void pickWorkspace()}
        />
        {run.messages.length === 0 && !running && !run.error && (
          <Starters
            onPick={(text) =>
              currentId && setDrafts((previous) => ({ ...previous, [currentId]: text }))
            }
          />
        )}
      </main>

      {panel && (
        <SidePanel
          kind={panel}
          messages={run.messages}
          revision={revision}
          sessionId={currentId}
          workspace={session?.workspace ?? null}
          onClose={() => setPanel(null)}
          onOpenPath={(path) => void openPath(path)}
          onUndo={() => void undo()}
        />
      )}

      {settingsTab && (
        <SettingsDialog
          config={config}
          initialTab={settingsTab}
          models={models}
          appInfo={appInfo}
          onClose={() => setSettingsTab(null)}
          onSave={saveSettings}
          onRefreshModels={async () => setModels(await api.listModels())}
          onOpenServer={() => {
            setSettingsTab(null);
            setServerOpen(true);
          }}
          onRestartServer={api.serverRestart}
        />
      )}

      {serverOpen && server && (
        <ServerPanel
          status={server}
          config={config}
          onClose={() => setServerOpen(false)}
          onOpenSettings={() => {
            setServerOpen(false);
            setSettingsTab("models");
          }}
        />
      )}

      {missingModel && !usesApi && !onboardingSkipped && !settingsTab && (
        <Onboarding
          config={config}
          models={models}
          onRefreshModels={async () => setModels(await api.listModels())}
          onDismiss={() => setOnboardingSkipped(true)}
          onUseApi={() => {
            setOnboardingSkipped(true);
            setSettingsTab("models");
          }}
          onComplete={async (modelPath, workspace) => {
            const imported = await api.importModel(modelPath);
            setConfig(
              await api.saveConfig({ ...imported, agent: { ...imported.agent, workspace } }),
            );
            setAppInfo(await api.getAppInfo());
            await api.serverStart();
          }}
        />
      )}

      {paletteOpen && <CommandPalette actions={actions} onClose={() => setPaletteOpen(false)} />}
      {confirmation && (
        <ConfirmDialog request={confirmation} onClose={() => setConfirmation(null)} />
      )}
      {run.approval && (
        <ApprovalDialog request={run.approval} onDecision={(allow) => void run.decide(allow)} />
      )}

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
