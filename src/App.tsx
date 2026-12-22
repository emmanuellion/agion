import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  BackupInfo,
  Config,
  Attachment,
  ModelCandidate,
  ProjectConfig,
  ServerStatus,
  SettingsTab,
} from "./lib/types";
import { api, errorMessage } from "./lib/api";
import { activeModelName, activeProfile, cn, shortcut } from "./lib/format";
import { blockingRun, runCapacity } from "./lib/runs";
import { serverActionAfterSave } from "./lib/serverAction";
import { useApiModels } from "./hooks/useApiModels";
import { useFileDrop } from "./hooks/useFileDrop";
import { useRunNotifications } from "./hooks/useRunNotifications";
import { useSessions } from "./hooks/useSessions";
import { useShortcuts } from "./hooks/useShortcuts";
import { useTheme } from "./hooks/useTheme";
import { useCredit } from "./hooks/useCredit";
import { useToasts } from "./hooks/useToasts";
import { Composer, type ModelChoice } from "./components/chat/Composer";
import { EmptyState, Starters } from "./components/chat/EmptyState";
import { ApprovalCard } from "./components/chat/ApprovalCard";
import { PlanPanel } from "./components/chat/PlanPanel";
import { Thread } from "./components/chat/Thread";
import { Sidebar } from "./components/layout/Sidebar";
import { SidePanel, type ConversationStats } from "./components/layout/SidePanel";
import { Topbar, type SidePanelKind } from "./components/layout/Topbar";
import { CommandPalette, type PaletteAction } from "./components/overlays/CommandPalette";
import { Onboarding } from "./components/overlays/Onboarding";
import { ServerPanel } from "./components/overlays/ServerPanel";
import { ToastStack } from "./components/overlays/Toast";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { ConfirmDialog, type Confirmation } from "./components/ui/ConfirmDialog";
import { ProjectDialog } from "./components/overlays/ProjectDialog";

type AgentRun = ReturnType<typeof useSessions>["run"];

/** Figures of the activity panel, or null before the first message. */
function conversationStats(run: AgentRun): ConversationStats | null {
  const { session } = run;
  const turns = run.messages.filter((message) => message.role === "user").length;
  return turns > 0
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
}

/** True when the chosen provider has no usable model to talk to. */
function isModelMissing(config: Config | null, appInfo: AppInfo | null): boolean {
  const usesApi = config?.model.provider === "api";
  const profile = config ? activeProfile(config) : undefined;
  return usesApi
    ? !(profile?.base_url && profile.model)
    : !config?.model_path || appInfo?.model?.exists === false;
}

export default function App() {
  const [config, setConfig] = useState<Config | null>(null);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [server, setServer] = useState<ServerStatus | null>(null);
  const [models, setModels] = useState<ModelCandidate[]>([]);
  const [fatal, setFatal] = useState<string | null>(null);

  const [drafts, setDrafts] = useState<Record<string, string>>({});
  /** Files joined to the next message, by conversation, like the drafts. */
  const [pending, setPending] = useState<Record<string, Attachment[]>>({});
  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  const [serverOpen, setServerOpen] = useState(false);
  /** New version of Agion, downloaded and waiting for a restart. */
  const [update, setUpdate] = useState<string | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [onboardingSkipped, setOnboardingSkipped] = useState(false);
  const [sidebarHidden, setSidebarHidden] = useState(false);
  const [panel, setPanel] = useState<SidePanelKind | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  /** Name of the project whose settings are open. */
  const [projectOpen, setProjectOpen] = useState<string | null>(null);

  const { toasts, push: toast, dismiss: dismissToast } = useToasts();
  const {
    run,
    sessions,
    currentId,
    revision,
    setRevision,
    start,
    newChat,
    selectSession,
    deleteSession,
    rename,
    workspaces,
    changeWorkspace,
    pickWorkspace,
    editSessions,
  } = useSessions(toast, config?.agent.workspace);
  const { session, running } = run;
  const stats = conversationStats(run);

  useTheme(config?.ui.theme ?? "system");
  // Read again after each run, and when the settings open or close: a price or
  // a statement may have changed there.
  const credit = useCredit(
    config?.model.provider === "api" ? activeProfile(config) : undefined,
    revision * 2 + (settingsTab ? 1 : 0),
    toast,
  );
  const apiModels = useApiModels(config?.model.profiles ?? []);
  useRunNotifications(run.runs, sessions, run.error !== null, selectSession);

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
        await start(list);
      } catch (cause) {
        if (!cancelled) setFatal(errorMessage(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [start]);

  // A scheduled task that could not start has no conversation to say it in.
  useEffect(() => {
    const subscription = listen<{ name: string; error: string }>("agion://task", (event) =>
      toast(
        "error",
        `La tâche planifiée « ${event.payload.name} » n'a pas pu démarrer : ${event.payload.error}`,
      ),
    );
    return () => void subscription.then((unlisten) => unlisten());
  }, [toast]);

  useEffect(() => {
    const subscription = listen<string>("agion://update", (event) => setUpdate(event.payload));
    // Announced while the window was away or loading.
    void api
      .updateReady()
      .then((version) => version && setUpdate(version))
      .catch(() => undefined);
    return () => void subscription.then((unlisten) => unlisten());
  }, []);

  // Server events are the fast path, the poll catches a missed one.
  useEffect(() => {
    const subscription = listen<ServerStatus>("agion://server", (event) =>
      setServer(event.payload),
    );
    const poll = window.setInterval(() => {
      void api
        .serverStatus()
        .then(setServer)
        .catch(() => undefined);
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
      const action = serverActionAfterSave(config, saved, server?.state);
      setConfig(saved);
      void api.getAppInfo().then(setAppInfo);
      void api.listModels().then(setModels);
      if (action === "stop") {
        // Its model is gone: a restart could only fail, and it would keep the memory.
        void api
          .serverStop()
          .then((status) => {
            setServer(status);
            toast("info", "Serveur local arrêté : son modèle a été retiré.");
          })
          .catch((cause) => toast("error", errorMessage(cause)));
      }
      // The settings dialog stays open and shows both messages itself.
      return { config: saved, restart: action === "restart" };
    },
    [config, server?.state, toast],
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

  // The backend renames a project's settings along with its conversations.
  const reloadConfig = useCallback(async () => setConfig(await api.getConfig()), []);

  /** Saves a project under its new name; renaming moves its conversations first. */
  const saveProject = (from: string) => async (next: ProjectConfig) => {
    if (next.name !== from) {
      await api.renameCollection(from, next.name);
      await editSessions(Promise.resolve());
    }
    const current = await api.getConfig();
    const projects = [...current.projects.filter((item) => item.name !== next.name), next];
    setConfig(await api.saveConfig({ ...current, projects }));
  };

  const undo = useCallback(async () => {
    try {
      toast("success", await api.undoLast());
      setRevision((value) => value + 1);
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  }, [toast]);

  /** Undoes one operation of the history, asking first when later ones touched the same files. */
  const undoBackup = useCallback(
    (entry: BackupInfo) => {
      const run = () =>
        api
          .undoBackup(entry.id)
          .then((message) => {
            toast("success", message);
            setRevision((value) => value + 1);
          })
          .catch((cause) => toast("error", errorMessage(cause)));
      if (entry.later.length === 0) return void run();
      setConfirmation({
        title: "Annuler cette modification ?",
        body: `Des modifications plus récentes touchent les mêmes fichiers : ${entry.later.join(", ")}. Annuler « ${entry.label} » écrasera ce qu'elles ont fait.`,
        confirmLabel: "Annuler quand même",
        danger: true,
        onConfirm: () => void run(),
      });
    },
    [toast, setRevision],
  );

  const startServer = useCallback(() => {
    api.serverStart().catch((cause) => {
      toast("error", errorMessage(cause));
      setServerOpen(true);
    });
  }, [toast]);

  const send = () => {
    if (!currentId) return;
    const text = (drafts[currentId] ?? "").trim();
    const files = pending[currentId] ?? [];
    if (!text && files.length === 0) return;
    setDrafts((previous) => ({ ...previous, [currentId]: "" }));
    setPending((previous) => ({ ...previous, [currentId]: [] }));
    void run.send(text, files).then((sent) => {
      if (sent) return;
      // Refused before it was stored: give the text and files back unless new ones came.
      setDrafts((previous) =>
        previous[currentId] ? previous : { ...previous, [currentId]: text },
      );
      setPending((previous) =>
        previous[currentId]?.length ? previous : { ...previous, [currentId]: files },
      );
    });
  };

  // A run that ended before taking the messages written to it: they go back to
  // the composer, with their files, so nothing is lost.
  const waiting = run.queued;
  const { dropQueued } = run;
  useEffect(() => {
    if (running || waiting.length === 0 || !currentId) return;
    const texts = waiting.map((item) => item.text).filter(Boolean);
    const files = waiting.flatMap((item) => item.attachments);
    setDrafts((previous) => ({
      ...previous,
      [currentId]: [previous[currentId], ...texts].filter(Boolean).join("\n"),
    }));
    setPending((previous) => ({
      ...previous,
      [currentId]: [...(previous[currentId] ?? []), ...files],
    }));
    dropQueued(currentId);
  }, [running, waiting, currentId, dropQueued]);

  /** Copies files next to the conversation on screen, then lists them under the draft. */
  const attach = async (adding: (id: string) => Promise<Attachment[]>) => {
    const id = currentId;
    if (!id) return;
    try {
      const added = await adding(id);
      setPending((previous) => ({ ...previous, [id]: [...(previous[id] ?? []), ...added] }));
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  };
  const dropping = useFileDrop((paths) => void attach((id) => api.addAttachments(id, paths)));

  useShortcuts({
    k: () => setPaletteOpen((value) => !value),
    n: () => void newChat(),
    ",": () => setSettingsTab("models"),
    b: () => setSidebarHidden((value) => !value),
  });

  const usesApi = config?.model.provider === "api";
  const missingModel = isModelMissing(config, appInfo);

  /** Reason the composer cannot send, or null when everything is ready. */
  const blocked = useMemo(() => {
    if (missingModel) {
      return usesApi
        ? "Complète le profil API dans les réglages pour écrire"
        : "Choisis un modèle dans les réglages pour écrire";
    }
    // An unloaded model comes back with the message itself.
    if (usesApi || server?.state === "running" || server?.unloaded) return null;
    return server?.state === "starting"
      ? "Le modèle charge, encore un instant"
      : "Démarre le serveur local pour écrire";
  }, [missingModel, usesApi, server?.state, server?.unloaded]);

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

  const project = config.projects.find((item) => item.name === session?.collection);
  // The conversation's own folder, else its project's, else the settings'.
  const workspace = session?.workspace ?? (project?.workspace || config.agent.workspace);
  // Grouped in the order they show; conversations appear only once something is typed.
  const actions: PaletteAction[] = [
    {
      id: "new",
      group: "Conversation",
      label: "Nouvelle conversation",
      hint: shortcut("N"),
      run: () => void newChat(),
    },
    // A run keeps the settings it started with: switching plan mode mid-run would only look applied.
    ...(running
      ? []
      : [
          {
            id: "plan",
            group: "Conversation",
            label: config.agent.plan_mode ? "Quitter le mode plan" : "Passer en mode plan",
            run: () =>
              void applyConfig((current) => ({
                ...current,
                agent: { ...current.agent, plan_mode: !current.agent.plan_mode },
              })),
          },
        ]),
    {
      id: "undo",
      group: "Conversation",
      label: "Annuler la dernière modification de fichier",
      run: () => void undo(),
    },
    {
      id: "workspace",
      group: "Conversation",
      label: "Ouvrir le dossier de travail",
      run: () => void openPath(workspace),
    },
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
      id: "history",
      group: "Affichage",
      label: "Afficher l'historique des modifications de fichiers",
      run: () => setPanel("history"),
    },
    {
      id: "sidebar",
      group: "Affichage",
      label: sidebarHidden ? "Afficher les conversations" : "Masquer les conversations",
      hint: shortcut("B"),
      run: () => setSidebarHidden((value) => !value),
    },
    ...(["system", "light", "dark"] as const).map((theme) => ({
      id: `theme-${theme}`,
      group: "Affichage",
      label: `Thème ${theme === "system" ? "du système" : theme === "light" ? "clair" : "sombre"}`,
      hint: config.ui.theme === theme ? "Actuel" : undefined,
      run: () => void applyConfig((current) => ({ ...current, ui: { ...current.ui, theme } })),
    })),
    {
      id: "settings",
      group: "Réglages",
      label: "Ouvrir les réglages",
      hint: shortcut(","),
      run: () => setSettingsTab("models"),
    },
    {
      id: "tools",
      group: "Réglages",
      label: "Choisir les outils de l'agent",
      run: () => setSettingsTab("tools"),
    },
    {
      id: "server",
      group: "Réglages",
      label: "Ouvrir le serveur local",
      run: () => setServerOpen(true),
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

  return (
    <div
      className={cn("app", sidebarHidden && "is-sidebar-hidden", panel && "has-panel")}
      data-width={config.ui.chat_width}
    >
      <Sidebar
        sessions={sessions}
        currentId={currentId}
        runs={run.runs}
        server={usesApi ? null : server}
        modelName={activeModelName(config)}
        serviceName={usesApi ? (activeProfile(config)?.name ?? null) : null}
        credit={credit}
        update={update}
        onUpdate={() =>
          setConfirmation({
            title: `Installer Agion ${update} ?`,
            body: "Agion se ferme, s'installe et se rouvre. Tes conversations et tes réglages restent en place.",
            confirmLabel: "Installer et redémarrer",
            onConfirm: () =>
              void api.installUpdate().catch((cause) => toast("error", errorMessage(cause))),
          })
        }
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
        onPin={(id, pinned) => void editSessions(api.setSessionPinned(id, pinned))}
        onOpenProject={setProjectOpen}
        onNewInProject={(name) => void newChat(name)}
        onOpenSettings={() => setSettingsTab("models")}
        onOpenServer={() => setServerOpen(true)}
      />

      {/* An empty conversation centres the greeting and the composer. */}
      <main
        className={cn("main", run.messages.length === 0 && !running && !run.error && "is-empty")}
      >
        <Topbar
          title={session?.title ?? "Agion"}
          renameDisabled={running}
          onRename={(title) => void rename(title)}
          onToggleSidebar={() => setSidebarHidden((value) => !value)}
          panel={panel}
          onPanel={setPanel}
          progress={running ? run.progress : null}
          workspace={workspace}
          workspaces={workspaces}
          onWorkspaceChange={(path) => void changeWorkspace(path)}
          onPickWorkspace={() => void pickWorkspace()}
        />

        <Thread
          sessionId={currentId}
          messages={run.messages}
          live={run.live}
          running={running}
          activity={run.activity}
          error={run.error}
          onOpenPath={openPath}
          onRegenerate={run.regenerate}
          onDismissError={() => run.setError(null)}
          empty={<EmptyState />}
        />

        <PlanPanel messages={run.messages} running={running} waiting={Boolean(run.approval)} />
        {run.approval && (
          <ApprovalCard
            request={run.approval}
            onDecision={(allow) => void run.decide(allow)}
            onAlways={async (rule) => {
              // Saved first: the calls that follow this one must find the rule.
              await applyConfig((current) => ({
                ...current,
                agent: { ...current.agent, always_allow: [...current.agent.always_allow, rule] },
              }));
              await run.decide(true);
            }}
          />
        )}
        <Composer
          value={currentId ? (drafts[currentId] ?? "") : ""}
          onChange={(text) =>
            currentId && setDrafts((previous) => ({ ...previous, [currentId]: text }))
          }
          onSend={send}
          onStop={() => void run.stop()}
          running={running}
          blocked={blocked}
          notice={notice}
          config={config}
          onAgentChange={(patch) =>
            void applyConfig((current) => ({ ...current, agent: { ...current.agent, ...patch } }))
          }
          apiModels={apiModels}
          onModelChange={(choice) => void selectModel(choice)}
          onOpenSettings={setSettingsTab}
          context={stats?.context ?? null}
          elsewhere={blockingRun(run.runs, sessions, currentId, runCapacity(config))}
          queued={waiting.map((item) => item.text || "Pièces jointes")}
          onError={(message) => toast("error", message)}
          onOpenSession={selectSession}
          attachments={currentId ? (pending[currentId] ?? []) : []}
          onAttachFiles={(paths) => void attach((id) => api.addAttachments(id, paths))}
          onAttachData={(name, data) =>
            void attach(async (id) => [await api.addAttachmentData(id, name, data)])
          }
          onRemoveAttachment={(path) =>
            currentId &&
            setPending((previous) => ({
              ...previous,
              [currentId]: (previous[currentId] ?? []).filter((file) => file.path !== path),
            }))
          }
          dropping={dropping}
        />
        {run.messages.length === 0 && !running && !run.error && (
          <Starters
            starters={config.ui.starters}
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
          stats={stats}
          revision={revision}
          sessionId={currentId}
          workspace={session?.workspace ?? null}
          onClose={() => setPanel(null)}
          onOpenPath={(path) => void openPath(path)}
          onUndo={() => void undo()}
          onUndoBackup={undoBackup}
        />
      )}

      {settingsTab && (
        <SettingsDialog
          config={config}
          initialTab={settingsTab}
          models={models}
          appInfo={appInfo}
          onClose={() => {
            setSettingsTab(null);
            // Deleting a plugin changes the settings at once, saved or not.
            void reloadConfig().catch(() => undefined);
          }}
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
      {projectOpen && (
        <ProjectDialog
          project={
            config.projects.find((item) => item.name === projectOpen) ?? {
              name: projectOpen,
              instructions: "",
              workspace: "",
            }
          }
          defaultWorkspace={config.agent.workspace}
          onSave={saveProject(projectOpen)}
          onDissolve={() => {
            setProjectOpen(null);
            setConfirmation({
              title: `Défaire le projet « ${projectOpen} » ?`,
              body: "Ses conversations restent, hors de tout projet. Ses consignes et son dossier sont oubliés.",
              confirmLabel: "Défaire le projet",
              danger: true,
              onConfirm: () =>
                void editSessions(api.renameCollection(projectOpen, null)).then(reloadConfig),
            });
          }}
          onClose={() => setProjectOpen(null)}
        />
      )}
      {confirmation && (
        <ConfirmDialog request={confirmation} onClose={() => setConfirmation(null)} />
      )}

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
