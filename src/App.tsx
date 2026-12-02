import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  ArrowRight,
  FilePlus2,
  FolderOpen,
  Cpu,
  FolderTree,
  Gauge,
  ListChecks,
  Palette,
  Settings,
  Plus,
  ListTree,
  Globe2,
  Loader2,
  PanelLeft,
  Sparkles,
  Undo2,
  Wrench,
  X,
} from "lucide-react";
import type {
  AgentEvent,
  AppInfo,
  ApprovalMode,
  ApprovalRequest,
  Config,
  Message,
  ModelCandidate,
  ServerStatus,
  Session,
  SessionSummary,
  Theme,
  Toast,
  ToastKind,
} from "./types";
import { api, errorMessage } from "./api";
import { cn, formatNumber, modelDisplayName } from "./helpers";
import { Sidebar } from "./components/Sidebar";
import { MessageView, LiveMessage } from "./components/MessageView";
import { Composer } from "./components/Composer";
import { SettingsModal } from "./components/SettingsModal";
import { ServerPanel } from "./components/ServerPanel";
import { ApprovalModal } from "./components/ApprovalModal";
import { ToastStack } from "./components/Toast";
import { Onboarding } from "./components/Onboarding";
import { FileTree } from "./components/FileTree";
import { RunTimeline } from "./components/RunTimeline";
import { CommandPalette } from "./components/CommandPalette";

type Live = { content: string; reasoning: string };
type ActiveTool = { name: string; summary: string; needs: boolean };

export default function App() {
  const [config, setConfig] = useState<Config | null>(null);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [currentId, setCurrentId] = useState<string | null>(null);
  const [currentSession, setCurrentSession] = useState<Session | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [live, setLive] = useState<Live | null>(null);
  const [running, setRunning] = useState(false);
  const [step, setStep] = useState<{ step: number; max_steps: number } | null>(null);
  const [contextUsage, setContextUsage] = useState<{ tokens: number; budget: number } | null>(null);
  const [activeTool, setActiveTool] = useState<ActiveTool | null>(null);
  const [server, setServer] = useState<ServerStatus | null>(null);
  const [models, setModels] = useState<ModelCandidate[]>([]);
  const [approval, setApproval] = useState<ApprovalRequest | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [serverOpen, setServerOpen] = useState(false);
  const [onboardingDismissed, setOnboardingDismissed] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);
  const [fatal, setFatal] = useState<string | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [sidebarHidden, setSidebarHidden] = useState(false);
  const [fileTreeOpen, setFileTreeOpen] = useState(false);
  const [timelineOpen, setTimelineOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [atBottom, setAtBottom] = useState(true);

  const currentIdRef = useRef<string | null>(null);
  const chatRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    currentIdRef.current = currentId;
  }, [currentId]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((value) => !value);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Apply the persisted theme before/after the config loads.
  useEffect(() => {
    const theme = config?.ui?.theme ?? "dark";
    document.documentElement.dataset.theme = theme;
    try {
      localStorage.setItem("agion-theme", theme);
    } catch {
      /* localStorage can be unavailable */
    }
  }, [config?.ui?.theme]);

  const pushToast = useCallback((kind: ToastKind, message: string) => {
    const id = crypto.randomUUID();
    setToasts((previous) => [...previous, { id, kind, message }]);
    window.setTimeout(
      () => setToasts((previous) => previous.filter((toast) => toast.id !== id)),
      5200,
    );
  }, []);

  const openLocalPath = useCallback(
    async (path: string) => {
      try {
        const info = await api.localPathInfo(path);
        if (info.dangerous) {
          const confirmed = window.confirm(
            `« ${info.name} » peut exécuter du code.\n\nOuvre-le uniquement si tu fais confiance à son contenu.`,
          );
          if (!confirmed) return;
        }
        await api.openLocalPath(path, info.dangerous);
      } catch (cause) {
        pushToast("error", errorMessage(cause));
      }
    },
    [pushToast],
  );

  const undoLast = useCallback(async () => {
    try {
      const message = await api.undoLast();
      pushToast("success", message);
    } catch (cause) {
      pushToast("error", errorMessage(cause));
    }
  }, [pushToast]);

  const loadSession = useCallback(async (id: string) => {
    const session = await api.getSession(id);
    setCurrentId(id);
    setCurrentSession(session);
    setMessages(session.messages);
    setLive(null);
    setActiveTool(null);
    setApproval(null);
    setErrorBanner(null);
    setContextUsage(null);
    setAtBottom(true);
  }, []);

  const refreshModels = useCallback(async () => {
    try {
      setModels(await api.listModels());
    } catch (cause) {
      pushToast("error", errorMessage(cause));
    }
  }, [pushToast]);

  // Initial load.
  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const [cfg, info, status, detected] = await Promise.all([
          api.getConfig(),
          api.getAppInfo(),
          api.serverStatus(),
          api.listModels(),
        ]);
        if (cancelled) return;
        setConfig(cfg);
        setAppInfo(info);
        setServer(status);
        setModels(detected);

        let list = await api.listSessions();
        if (list.length === 0) {
          const created = await api.createSession();
          list = await api.listSessions();
          if (!cancelled) await loadSession(created.id);
        } else if (!cancelled) {
          await loadSession(list[0].id);
        }
        if (!cancelled) setSessions(list);
      } catch (cause) {
        if (!cancelled) setFatal(errorMessage(cause));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [loadSession]);

  // Server status polling (events are the fast path, this is a safety net).
  useEffect(() => {
    const id = window.setInterval(() => {
      void api
        .serverStatus()
        .then(setServer)
        .catch(() => undefined);
    }, 4000);
    return () => window.clearInterval(id);
  }, []);

  // Agent + server events.
  useEffect(() => {
    let unlistenAgent: (() => void) | undefined;
    let unlistenServer: (() => void) | undefined;

    void listen<AgentEvent>("agion://agent", (event) => {
      const payload = event.payload;
      if ("session_id" in payload && payload.session_id !== currentIdRef.current) {
        return;
      }
      switch (payload.type) {
        case "run_started":
          setRunning(true);
          setLive(null);
          setContextUsage(null);
          break;
        case "context":
          setContextUsage({ tokens: payload.tokens, budget: payload.budget });
          break;
        case "context_compacted":
          setContextUsage({ tokens: payload.tokens, budget: payload.budget });
          pushToast(
            "info",
            `Contexte compacté : ${payload.summarized_messages} messages résumés.`,
          );
          break;
        case "step":
          setStep({ step: payload.step, max_steps: payload.max_steps });
          break;
        case "delta":
          setLive((previous) => {
            const base = previous ?? { content: "", reasoning: "" };
            return payload.kind === "reasoning"
              ? { content: base.content, reasoning: base.reasoning + payload.text }
              : { content: base.content + payload.text, reasoning: base.reasoning };
          });
          break;
        case "message":
          setMessages((previous) =>
            previous.some((message) => message.id === payload.message.id)
              ? previous
              : [...previous, payload.message],
          );
          if (payload.message.role === "assistant") setLive(null);
          if (payload.message.role === "tool") setActiveTool(null);
          break;
        case "tool_started":
          setActiveTool({
            name: payload.name,
            summary: payload.summary,
            needs: payload.needs_approval,
          });
          break;
        case "approval_request":
          setApproval({
            session_id: payload.session_id,
            call_id: payload.call_id,
            name: payload.name,
            args: payload.args,
            risk: payload.risk,
            summary: payload.summary,
            reason: payload.reason,
          });
          break;
        case "approval_resolved":
          setApproval((previous) =>
            previous?.call_id === payload.call_id ? null : previous,
          );
          if (!payload.allowed) pushToast("info", "Action refusée.");
          break;
        case "tool_finished":
          setActiveTool(null);
          break;
        case "context_trimmed":
          pushToast(
            "warning",
            `Contexte allégé : ${payload.dropped} anciens messages retirés.`,
          );
          break;
        case "run_finished": {
          setRunning(false);
          setLive(null);
          setActiveTool(null);
          setStep(null);
          setApproval(null);
          const id = currentIdRef.current;
          if (id) {
            void api
              .getSession(id)
              .then((session) => {
                setCurrentSession(session);
                setMessages(session.messages);
              })
              .catch(() => undefined);
          }
          void api.listSessions().then(setSessions).catch(() => undefined);
          break;
        }
        case "error":
          setRunning(false);
          setLive(null);
          setActiveTool(null);
          setStep(null);
          setApproval(null);
          if (payload.message.toLowerCase().includes("annulée")) {
            pushToast("info", payload.message);
          } else {
            setErrorBanner(payload.message);
          }
          break;
      }
    }).then((fn) => {
      unlistenAgent = fn;
    });

    void listen<ServerStatus>("agion://server", (event) => {
      setServer(event.payload);
      if (event.payload.state === "error" && event.payload.error) {
        pushToast("error", "Le serveur llama a rencontré une erreur.");
      }
    }).then((fn) => {
      unlistenServer = fn;
    });

    return () => {
      unlistenAgent?.();
      unlistenServer?.();
    };
  }, [pushToast]);

  // Auto scroll.
  useEffect(() => {
    if (!atBottom) return;
    const el = chatRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [messages, live, activeTool, atBottom]);

  const send = useCallback(
    async (text: string) => {
      if (!currentId || running) return;
      setRunning(true);
      setErrorBanner(null);
      setLive(null);
      setActiveTool(null);
      try {
        await api.sendMessage(currentId, text);
      } catch (cause) {
        setRunning(false);
        setErrorBanner(errorMessage(cause));
      }
    },
    [currentId, running],
  );

  const stop = useCallback(async () => {
    if (!currentId) return;
    try {
      await api.cancelRun(currentId);
    } catch (cause) {
      pushToast("info", errorMessage(cause));
    }
  }, [currentId, pushToast]);

  const newChat = useCallback(async () => {
    if (running) return;
    try {
      const created = await api.createSession();
      setSessions(await api.listSessions());
      await loadSession(created.id);
    } catch (cause) {
      pushToast("error", errorMessage(cause));
    }
  }, [running, loadSession, pushToast]);

  const selectSession = useCallback(
    async (id: string) => {
      if (running && id !== currentId) {
        pushToast("warning", "Attends la fin de la génération pour changer de conversation.");
        return;
      }
      try {
        await loadSession(id);
      } catch (cause) {
        pushToast("error", errorMessage(cause));
      }
    },
    [running, currentId, loadSession, pushToast],
  );

  const deleteSession = useCallback(
    async (id: string) => {
      if (running) return;
      if (!window.confirm("Supprimer définitivement cette conversation ?")) return;
      try {
        await api.deleteSession(id);
        let list = await api.listSessions();
        if (list.length === 0) {
          const created = await api.createSession();
          list = await api.listSessions();
          await loadSession(created.id);
        } else if (currentId === id) {
          await loadSession(list[0].id);
        }
        setSessions(list);
      } catch (cause) {
        pushToast("error", errorMessage(cause));
      }
    },
    [running, currentId, loadSession, pushToast],
  );

  const saveConfig = useCallback(
    async (next: Config) => {
      const saved = await api.saveConfig(next);
      setConfig(saved);
      document.documentElement.dataset.theme = saved.ui.theme;
      try {
        localStorage.setItem("agion-theme", saved.ui.theme);
      } catch {
        /* ignore */
      }
      setAppInfo(await api.getAppInfo());
      setModels(await api.listModels());
      const serverChanged =
        !config ||
        next.model_path !== config.model_path ||
        JSON.stringify(next.server) !== JSON.stringify(config.server);
      if (server?.state === "running" && serverChanged) {
        pushToast("info", "Réglages enregistrés. Redémarre le serveur pour les appliquer.");
      } else {
        pushToast("success", "Réglages enregistrés.");
      }
    },
    [server?.state, pushToast, config],
  );

  const changeTheme = useCallback(
    async (theme: Theme) => {
      if (!config) return;
      const next: Config = { ...config, ui: { ...config.ui, theme } };
      setConfig(next);
      document.documentElement.dataset.theme = theme;
      try {
        localStorage.setItem("agion-theme", theme);
      } catch {
        /* ignore */
      }
      try {
        const saved = await api.saveConfig(next);
        setConfig(saved);
      } catch (cause) {
        document.documentElement.dataset.theme = config.ui.theme;
        setConfig(config);
        pushToast("error", errorMessage(cause));
      }
    },
    [config, pushToast],
  );

  const changeApprovalMode = useCallback(
    async (mode: ApprovalMode) => {
      if (!config) return;
      const previous = config;
      const next: Config = {
        ...config,
        agent: { ...config.agent, approval_mode: mode },
      };
      setConfig(next);
      const label =
        mode === "auto_safe"
          ? "Sûr : écritures et suppressions demandent une validation"
          : mode === "always_ask"
            ? "Tout demander : chaque outil attend une validation"
            : "Tout autoriser : aucune confirmation";
      try {
        const saved = await api.saveConfig(next);
        setConfig(saved);
        pushToast("success", `Autorisations : ${label}`);
      } catch (cause) {
        setConfig(previous);
        pushToast("error", errorMessage(cause));
      }
    },
    [config, pushToast],
  );

  const switchModel = useCallback(
    async (selection: string) => {
      if (!config) return;
      if (selection === "local") {
        await saveConfig({
          ...config,
          model: { ...config.model, provider: "local" },
        });
        return;
      }
      const id = selection.startsWith("api:") ? selection.slice(4) : "";
      const profile = config.model.profiles.find((item) => item.id === id);
      if (!profile) return;
      await saveConfig({
        ...config,
        model: {
          ...config.model,
          provider: "api",
          active_profile: profile.id,
          api_base_url: profile.base_url,
          api_key: profile.api_key,
          api_model: profile.model,
        },
      });
    },
    [config, saveConfig],
  );

  const changePlanMode = useCallback(
    async (enabled: boolean) => {
      if (!config) return;
      const previous = config;
      const next: Config = {
        ...config,
        agent: { ...config.agent, plan_mode: enabled },
      };
      setConfig(next);
      try {
        const saved = await api.saveConfig(next);
        setConfig(saved);
        pushToast(
          "success",
          enabled
            ? "Mode plan activé : lecture seule, aucun fichier modifié."
            : "Mode plan désactivé.",
        );
      } catch (cause) {
        setConfig(previous);
        pushToast("error", errorMessage(cause));
      }
    },
    [config, pushToast],
  );

  const completeOnboarding = useCallback(
    async (modelPath: string, workspace: string) => {
      if (!config) return;
      const imported = await api.importModel(modelPath);
      const saved = await api.saveConfig({
        ...imported,
        agent: { ...imported.agent, workspace },
      });
      setConfig(saved);
      setAppInfo(await api.getAppInfo());
      await api.serverStart();
      pushToast("success", "Olala démarre en local.");
    },
    [config, pushToast],
  );

  const decideApproval = useCallback(
    async (allow: boolean) => {
      if (!approval) return;
      const callId = approval.call_id;
      setApproval(null);
      try {
        await api.resolveApproval(callId, allow);
      } catch (cause) {
        pushToast("error", errorMessage(cause));
      }
    },
    [approval, pushToast],
  );

  const startServer = useCallback(async () => {
    try {
      await api.serverStart();
    } catch (cause) {
      setErrorBanner(errorMessage(cause));
      setServerOpen(true);
    }
  }, []);

  // Keyboard shortcuts.
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      const meta = event.metaKey || event.ctrlKey;
      if (meta && event.key.toLowerCase() === "n") {
        event.preventDefault();
        void newChat();
      }
      if (meta && event.key === ",") {
        event.preventDefault();
        setSettingsOpen(true);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [newChat]);

  if (!config) {
    return (
      <div className="splash">
        <img src="/icon.png" alt="" />
        {fatal ? (
          <div className="splash__error">
            <AlertTriangle size={18} />
            <span>{fatal}</span>
          </div>
        ) : (
          <div className="splash__loading">
            <Loader2 size={18} className="spin" />
            Chargement d'Agion…
          </div>
        )}
      </div>
    );
  }

  const apiConfigured = Boolean(
    config.model.api_base_url.trim() && config.model.api_model.trim(),
  );
  const apiActive = config.model.provider === "api" && apiConfigured;
  const activeApiProfile =
    config.model.profiles.find((profile) => profile.id === config.model.active_profile) ??
    config.model.profiles[0];
  const modelSelection = apiActive ? `api:${activeApiProfile?.id ?? ""}` : "local";
  const missingModel =
    config.model.provider === "api"
      ? !apiConfigured
      : !config.model_path || appInfo?.model?.exists === false;
  const serverReady = apiActive || server?.state === "running";
  const canChat = apiActive || (serverReady && !missingModel);
  const showOnboarding =
    !onboardingDismissed && missingModel && config.model.provider === "local";
  const banner =
    errorBanner ??
    (server?.state === "error" && !apiActive ? server.error : null) ??
    (!missingModel && !apiActive && server?.state === "stopped"
      ? "Le serveur llama est arrêté."
      : null);

  const scrollToBottom = () => {
    setAtBottom(true);
    const el = chatRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  };

  return (
    <div className={cn("app", sidebarHidden && "app--sidebar-hidden")}>
      <Sidebar
        sessions={sessions}
        currentId={currentId}
        running={running}
        server={server}
        modelName={config.model_path ?? ""}
        apiActive={apiActive}
        apiModel={config.model.api_model}
        theme={config.ui?.theme ?? "dark"}
        onToggleTheme={() => void changeTheme(config.ui?.theme === "light" ? "dark" : "light")}
        onNew={() => void newChat()}
        onSelect={(id) => void selectSession(id)}
        onDelete={(id) => void deleteSession(id)}
        onOpenSettings={() => setSettingsOpen(true)}
        onOpenServer={() => setServerOpen(true)}
      />

      <main className="main">
        <header className="topbar">
          <div className="topbar__left">
            <button
              type="button"
              className="icon-button sidebar-toggle"
              onClick={() => setSidebarHidden((value) => !value)}
              title="Afficher/masquer la barre latérale"
            >
              <PanelLeft size={17} />
            </button>
            <button
              type="button"
              className={cn("icon-button", fileTreeOpen && "is-active")}
              onClick={() => setFileTreeOpen((value) => !value)}
              title="Explorateur de fichiers"
            >
              <FolderTree size={17} />
            </button>
            <button
              type="button"
              className={cn("icon-button", timelineOpen && "is-active")}
              onClick={() => setTimelineOpen((value) => !value)}
              title="Timeline du run"
            >
              <ListTree size={17} />
            </button>
            <div className="topbar__title">
              <h1>{currentSession?.title ?? "Agion"}</h1>
              <p>
                {messages.length} message{messages.length > 1 ? "s" : ""} ·{" "}
                {apiActive
                  ? config.model.api_model
                  : modelDisplayName(config.model_path)}
                {currentSession && currentSession.usage.total_tokens > 0 && (
                  <> · {formatNumber(currentSession.usage.total_tokens)} tokens</>
                )}
              </p>
            </div>
          </div>
          <div className="topbar__right">
            <label className="model-switch" title="Changer de modèle ou de fournisseur">
              <Cpu size={14} />
              <select value={modelSelection} onChange={(event) => void switchModel(event.target.value)}>
                <option value="local">
                  Local · {modelDisplayName(config.model_path)}
                </option>
                {config.model.profiles.map((profile) => (
                  <option key={profile.id} value={`api:${profile.id}`}>
                    {profile.name || "API"} · {profile.model || "modèle non défini"}
                  </option>
                ))}
              </select>
            </label>
            <button
              type="button"
              className="icon-button"
              onClick={() => void undoLast()}
              disabled={running}
              title="Annuler la dernière modification"
            >
              <Undo2 size={16} />
            </button>
            {contextUsage && contextUsage.budget > 0 && (
              <span
                className="pill pill--context"
                title={`${formatNumber(contextUsage.tokens)} / ${formatNumber(contextUsage.budget)} tokens`}
              >
                <Gauge size={13} />
                {Math.min(100, Math.round((contextUsage.tokens / contextUsage.budget) * 100))}%
              </span>
            )}
            {running && step && (
              <span className="pill pill--step">
                <Sparkles size={13} />
                Étape {step.step}/{step.max_steps}
              </span>
            )}
          </div>
        </header>

        {(banner || missingModel) && (
          <div className="banner">
            <AlertTriangle size={16} className="banner__icon" />
            <span className="banner__text">
              {missingModel
                ? config.model.provider === "api"
                  ? "API incomplète : renseigne l'URL et le modèle dans les réglages."
                  : "Aucun modèle Olala configuré. Choisis un fichier .gguf pour commencer."
                : banner}
            </span>
            {missingModel ? (
              <button
                type="button"
                className="button small"
                onClick={() => setSettingsOpen(true)}
              >
                Ouvrir les réglages
              </button>
            ) : (
              <>
                {!apiActive && server?.state === "stopped" && (
                  <button type="button" className="button small" onClick={() => void startServer()}>
                    Démarrer
                  </button>
                )}
                <button
                  type="button"
                  className="button small ghost"
                  onClick={() => setServerOpen(true)}
                >
                  Voir le serveur
                </button>
              </>
            )}
            {errorBanner && (
              <button
                type="button"
                className="icon-button small"
                onClick={() => setErrorBanner(null)}
                aria-label="Masquer"
              >
                <X size={15} />
              </button>
            )}
          </div>
        )}

        <div
          className="chat"
          ref={chatRef}
          onScroll={(event) => {
            const el = event.currentTarget;
            setAtBottom(el.scrollHeight - el.scrollTop - el.clientHeight < 120);
          }}
        >
          <div className="messages">
            {messages.length === 0 && !running ? (
              <EmptyState
                workspace={config.agent.workspace}
                disabled={!canChat}
                onPick={(text) => void send(text)}
              />
            ) : (
              messages.map((message) => (
                <MessageView
                  key={message.id}
                  message={message}
                  onOpenPath={openLocalPath}
                />
              ))
            )}

            {activeTool && (
              <div className="active-tool">
                <Loader2 size={15} className="spin" />
                <span className="active-tool__summary">{activeTool.summary}</span>
                <code>{activeTool.name}</code>
              </div>
            )}

            {(live || (running && !activeTool)) && (
              <LiveMessage
                content={live?.content ?? ""}
                reasoning={live?.reasoning ?? ""}
                onOpenPath={openLocalPath}
              />
            )}
          </div>

          {!atBottom && (messages.length > 0 || live) && (
            <button type="button" className="scroll-bottom" onClick={scrollToBottom}>
              <ArrowRight size={15} className="scroll-bottom__icon" />
              Revenir en bas
            </button>
          )}
        </div>

        <Composer
          onSend={(text) => void send(text)}
          onStop={() => void stop()}
          running={running}
          disabled={!canChat || running}
          approvalMode={config.agent.approval_mode}
          onApprovalModeChange={(mode) => void changeApprovalMode(mode)}
          planMode={config.agent.plan_mode}
          onPlanModeChange={(enabled) => void changePlanMode(enabled)}
        />
      </main>

      {fileTreeOpen && (
        <FileTree
          onClose={() => setFileTreeOpen(false)}
          onOpenPath={(path) => void openLocalPath(path)}
        />
      )}

      {timelineOpen && (
        <RunTimeline messages={messages} onClose={() => setTimelineOpen(false)} />
      )}

      <SettingsModal
        visible={settingsOpen}
        config={config}
        models={models}
        appInfo={appInfo}
        server={server ?? appInfo?.server ?? defaultServer()}
        onClose={() => setSettingsOpen(false)}
        onSave={saveConfig}
        onRefreshModels={refreshModels}
        onOpenServer={() => {
          setSettingsOpen(false);
          setServerOpen(true);
        }}
      />

      {serverOpen && server && (
        <ServerPanel
          status={server}
          config={config}
          appInfo={appInfo}
          onClose={() => setServerOpen(false)}
          onOpenSettings={() => {
            setServerOpen(false);
            setSettingsOpen(true);
          }}
        />
      )}

      {approval && (
        <ApprovalModal request={approval} onDecision={(allow) => void decideApproval(allow)} />
      )}

      {showOnboarding && (
        <Onboarding
          config={config}
          models={models}
          onComplete={completeOnboarding}
          onRefreshModels={refreshModels}
          onDismiss={() => setOnboardingDismissed(true)}
          onUseApi={() => {
            setOnboardingDismissed(true);
            setSettingsOpen(true);
          }}
        />
      )}

      {paletteOpen && config && (
        <CommandPalette
          onClose={() => setPaletteOpen(false)}
          actions={[
            {
              id: "new-chat",
              label: "Nouvelle conversation",
              hint: "Démarrer un chat vierge",
              icon: <Plus size={14} />,
              run: () => void newChat(),
            },
            {
              id: "settings",
              label: "Ouvrir les réglages",
              hint: "Modèle, agent, skills, apparence",
              icon: <Settings size={14} />,
              run: () => setSettingsOpen(true),
            },
            {
              id: "files",
              label: fileTreeOpen ? "Fermer l'explorateur" : "Ouvrir l'explorateur",
              hint: "Arborescence du workspace",
              icon: <FolderTree size={14} />,
              run: () => setFileTreeOpen((value) => !value),
            },
            {
              id: "timeline",
              label: timelineOpen ? "Fermer la timeline" : "Ouvrir la timeline",
              hint: "Événements du run",
              icon: <ListTree size={14} />,
              run: () => setTimelineOpen((value) => !value),
            },
            {
              id: "plan",
              label: config.agent.plan_mode ? "Désactiver le mode Plan" : "Activer le mode Plan",
              hint: "Lecture seule, proposition de plan",
              icon: <ListChecks size={14} />,
              run: () => void changePlanMode(!config.agent.plan_mode),
            },
            {
              id: "theme",
              label: "Changer de thème",
              hint: "Sombre / clair",
              icon: <Palette size={14} />,
              run: () => void changeTheme(config.ui.theme === "dark" ? "light" : "dark"),
            },
            {
              id: "workspace",
              label: "Ouvrir le dossier de travail",
              hint: config.agent.workspace,
              icon: <FolderOpen size={14} />,
              run: () => void openLocalPath(config.agent.workspace),
            },
          ]}
        />
      )}

      <ToastStack
        toasts={toasts}
        onDismiss={(id) =>
          setToasts((previous) => previous.filter((toast) => toast.id !== id))
        }
      />
    </div>
  );
}

function defaultServer(): ServerStatus {
  return {
    state: "stopped",
    port: 0,
    model: null,
    pid: null,
    error: null,
    started_at: null,
    ctx: 0,
    binary: null,
    log_path: null,
  };
}

function EmptyState({
  workspace,
  disabled,
  onPick,
}: {
  workspace: string;
  disabled: boolean;
  onPick: (text: string) => void;
}) {
  const suggestions = [
    {
      icon: FolderOpen,
      title: "Explorer mon espace",
      text: "Liste les fichiers de mon espace de travail et propose-moi un plan pour les organiser.",
    },
    {
      icon: FilePlus2,
      title: "Créer un document",
      text: "Crée un fichier todo.md avec une liste de priorités pour aujourd'hui.",
    },
    {
      icon: Globe2,
      title: "Chercher sur le web",
      text: "Cherche les dernières actualités sur les modèles de langage locaux et résume-les avec tes sources.",
    },
  ];

  return (
    <div className="empty">
      <div className="empty__logo">
        <img src="/icon.png" alt="" />
      </div>
      <h2>Que puis-je faire pour toi ?</h2>
      <p className="empty__sub">
        Je tourne en local avec Olala. Je peux lire et modifier tes documents, chercher sur
        Internet et exécuter des actions dans <code>{workspace}</code>.
      </p>
      <div className="suggestions">
        {suggestions.map((suggestion) => {
          const Icon = suggestion.icon;
          return (
            <button
              type="button"
              key={suggestion.title}
              className="suggestion"
              disabled={disabled}
              onClick={() => onPick(suggestion.text)}
            >
              <span className="suggestion__icon">
                <Icon size={18} />
              </span>
              <span>
                <span className="suggestion__title">{suggestion.title}</span>
                <span className="suggestion__text">{suggestion.text}</span>
              </span>
              <ArrowRight size={15} className="suggestion__arrow" />
            </button>
          );
        })}
      </div>
      <div className="empty__hint">
        <Wrench size={13} />
        Outils fichiers et web · approbation avant chaque action sensible
      </div>
    </div>
  );
}
