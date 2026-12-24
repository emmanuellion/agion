import { Fragment, Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type {
  Message,
  AppInfo,
  BackupInfo,
  Config,
  Attachment,
  ModelCandidate,
  ProjectConfig,
  ServerStatus,
  Session,
  SettingsTab,
} from "./lib/types";
import { api, errorMessage } from "./lib/api";
import { activeModelName, activeProfile, cn, formatNumber, shortcut } from "./lib/format";
import { EFFORTS, effortsOf, fitEffort } from "./lib/efforts";
import {
  LOCAL,
  choiceLabel,
  configOf,
  isClaudeCode,
  modelGroups,
  modelsTab,
  sessionModel,
  withModel,
  type ModelChoice,
} from "./lib/models";
import { sessionCostFigure, sessionTokens } from "./lib/usage";
import { blockingRun, cacheLife, coldTokens, lastRead } from "./lib/runs";
import { enumeration } from "./lib/schedule";
import { serverActionAfterSave } from "./lib/serverAction";
import { languageOf } from "./lib/lines";
import { changesIn, isMedia, isPage, pagesOf, undoOf, type Undo } from "./lib/work";
import { useApiModels } from "./hooks/useApiModels";
import { useFileDrop } from "./hooks/useFileDrop";
import { useRunNotifications } from "./hooks/useRunNotifications";
import { usePaneSizes } from "./hooks/usePaneSizes";
import { useSessionDrag } from "./hooks/useSessionDrag";
import { useSessions } from "./hooks/useSessions";
import { useShortcuts } from "./hooks/useShortcuts";
import { useTheme } from "./hooks/useTheme";
import { useCredit } from "./hooks/useCredit";
import { useTodayUsage } from "./hooks/useTodayUsage";
import { useToasts } from "./hooks/useToasts";
import { Composer } from "./components/chat/Composer";
import { MediaSession } from "./components/chat/Media";
import { EmptyState, Starters } from "./components/chat/EmptyState";
import { Season } from "./components/chat/Season";
import { Home } from "./components/chat/Home";
import { ApprovalCard } from "./components/chat/ApprovalCard";
import { PlanPanel } from "./components/chat/PlanPanel";
import { Thread } from "./components/chat/Thread";
import { Sidebar } from "./components/layout/Sidebar";
import { LivePanel } from "./components/layout/LivePanel";
import { SidePanel, type ConversationStats } from "./components/layout/SidePanel";
import { CacheMeter } from "./components/layout/CacheMeter";
import { TokenCounter } from "./components/layout/TokenCounter";
import { Topbar, type SidePanelKind } from "./components/layout/Topbar";
import { CommandPalette, type PaletteAction } from "./components/overlays/CommandPalette";
import { Onboarding } from "./components/overlays/Onboarding";
import { ServerPanel } from "./components/overlays/ServerPanel";
import { ToastStack } from "./components/overlays/Toast";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { ConfirmDialog, type Confirmation } from "./components/ui/ConfirmDialog";
import { Dialog } from "./components/ui/Dialog";
import { ProjectDialog } from "./components/overlays/ProjectDialog";

type AgentRun = ReturnType<typeof useSessions>["run"];

/** What `/help` lists. */
const COMMANDS: Array<[string, string]> = [
  ["/goal <objectif>", "Fixe l'objectif de la conversation ; /goal off l'efface."],
  ["/compact [focus]", "Résume la conversation pour la raccourcir."],
  ["/model <nom>", "Change le model de cette conversation."],
  ["/effort <niveau>", "Change l'effort (low, medium, high, max…)."],
  ["/plan <demande>", "Lance la demande en plan mode, sans rien modifier."],
  ["/stats", "Tokens, cache, coût et context de la conversation."],
  ["/help", "Cette liste."],
  ["@<fichier>", "Joint un fichier du projet à ton message."],
  ["/<skill>", "Charge un skill activé (ex. /blender)."],
  ["/<serveur MCP>", "Insère un prompt d'un serveur MCP."],
];

/** Figures of the activity panel, or null before the first message. */
function conversationStats(run: ReturnType<AgentRun["view"]>): ConversationStats | null {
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

/** Loaded at the first terminal: most conversations never open one. */
const TerminalPanel = lazy(() => import("./components/chat/TerminalPanel"));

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
  const [helpOpen, setHelpOpen] = useState(false);
  const [onboardingSkipped, setOnboardingSkipped] = useState(false);
  const [sidebarHidden, setSidebarHidden] = useState(false);
  const [panel, setPanel] = useState<SidePanelKind | null>(null);
  /** Conversations showing their terminal. */
  const [terminals, setTerminals] = useState<string[]>([]);
  const toggleTerminal = (id: string) =>
    setTerminals((shown) =>
      shown.includes(id) ? shown.filter((other) => other !== id) : [...shown, id],
    );
  /** File to show in the files panel, and its conversation. */
  const [opened, setOpened] = useState<{ path: string; sessionId: string | null } | null>(null);
  useEffect(() => {
    if (panel !== "files") setOpened(null);
  }, [panel]);
  /** Page picked for the live panel; without it, the best one of the conversation. */
  const [page, setPage] = useState<string | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  /** Name of the project whose settings are open. */
  const [projectOpen, setProjectOpen] = useState<string | null>(null);

  const { toasts, push: toast, dismiss: dismissToast } = useToasts();
  const {
    run,
    sessions,
    currentId,
    panes,
    splits,
    focus,
    openBeside,
    duplicate,
    separate,
    revision,
    setRevision,
    start,
    newChat,
    selectSession,
    deleteSessions,
    workspaces,
    changeWorkspace,
    pickWorkspace,
    editSessions,
  } = useSessions(toast, config?.agent.workspace);
  const { session, running } = run;
  const stats = conversationStats(run);

  // The window tells the backend it is alive; if it stops, the backend reloads
  // it. On load, the runs that kept going are shown as still running.
  useEffect(() => {
    const timer = window.setInterval(() => void api.uiSeen().catch(() => undefined), 1000);
    return () => window.clearInterval(timer);
  }, []);
  useEffect(() => {
    void api
      .runningSessions()
      .then((ids) => run.resume(ids))
      .catch(() => undefined);
    // Once, when the window loads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useTheme(config?.ui.theme ?? "system", config?.ui.palette ?? "sable", config?.ui.accent ?? "");
  const apiModels = useApiModels(config?.model.profiles ?? []);
  /** The settings with the model of a conversation, and an effort that model takes. */
  const settingsOf = (config: Config, own: Session["choice"], choice?: ModelChoice): Config => {
    const mine = configOf(config, own);
    const next = choice ? withModel(mine, choice) : mine;
    const effort = fitEffort(next.agent.reasoning_effort, effortsOf(next, apiModels));
    return { ...next, agent: { ...next.agent, reasoning_effort: effort } };
  };
  /** Those of the conversation with the focus. */
  const mine = config && settingsOf(config, session?.choice);
  // Read again after each run, and when the settings open or close: a price or
  // a statement may have changed there.
  const credit = useCredit(
    mine?.model.provider === "api" ? activeProfile(mine) : undefined,
    revision * 2 + (settingsTab ? 1 : 0),
    toast,
  );
  // What the day consumed on the connection in use: the local model counts under "local".
  const today = useTodayUsage(
    mine ? (mine.model.provider === "api" ? (activeProfile(mine)?.id ?? null) : "local") : null,
    revision * 2 + (settingsTab ? 1 : 0),
  );
  useRunNotifications(
    run.runs,
    sessions,
    (id) => run.view(id).error !== null,
    selectSession,
    config?.ui.sounds,
  );

  const pages = useMemo(() => pagesOf(run.messages), [run.messages]);
  // The first page the agent makes shows by itself, once, where there is room for it.
  const followed = useRef<{ id: string | null; pages: number; shown: Set<string> }>({
    id: null,
    pages: 0,
    shown: new Set(),
  });
  useEffect(() => {
    const last = followed.current;
    const isNew = last.id === currentId && pages.length > last.pages;
    last.id = currentId;
    last.pages = pages.length;
    if (!currentId || !running || !isNew || last.shown.has(currentId)) return;
    if (panel || panes.length > 1 || window.innerWidth < 1100) return;
    last.shown.add(currentId);
    setPanel("page");
  }, [currentId, pages, running, panel, panes.length]);
  const panesRef = useRef<HTMLDivElement>(null);
  const dropped = useRef(false);
  const {
    drag,
    label: dragLabel,
    start: startDrag,
  } = useSessionDrag(panesRef, (id, at) => {
    dropped.current = true;
    void openBeside(id, at);
  });
  const paneSizes = usePaneSizes(panesRef, panes, splits);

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
            toast("info", "Serveur local arrêté : son model a été retiré.");
          })
          .catch((cause) => toast("error", errorMessage(cause)));
      }
      // The settings dialog stays open and shows both messages itself.
      return { config: saved, restart: action === "restart" };
    },
    [config, server?.state, toast],
  );

  /** Starts the local server on another file. False when it could not, which is said. */
  const loadLocal = async (next: Config): Promise<boolean> => {
    // The server holds one model: changing it would cut the answers being written.
    if (Object.values(run.runs).some((mark) => mark.state === "running")) {
      toast("error", "Une conversation génère encore. Attends sa fin pour changer de model local.");
      return false;
    }
    try {
      setConfig(await api.saveConfig(next));
      void api.getAppInfo().then(setAppInfo);
      setServer(await api.serverRestart());
      return true;
    } catch (cause) {
      toast("error", errorMessage(cause));
      return false;
    }
  };

  /** Gives a conversation the model and the effort of these settings, and to it alone. */
  const keepModel = (id: string, next: Config) =>
    editSessions(api.setSessionModel(id, sessionModel(next)));

  const selectModel = async (id: string, choice: ModelChoice): Promise<boolean> => {
    if (!config) return false;
    if (choice.profile === LOCAL && choice.model !== config.model_path) {
      if (!(await loadLocal({ ...config, model_path: choice.model }))) return false;
    }
    return keepModel(id, settingsOf(config, run.view(id).session?.choice, choice));
  };

  /** Has a model summarise the conversation, then goes on with it. */
  const compactTo = async (id: string, choice: ModelChoice) => {
    if (!config) return;
    const ready =
      choice.model === config.model_path &&
      (server?.state === "running" || server?.state === "starting" || server?.unloaded);
    if (choice.profile === LOCAL && !ready) {
      // The model in use stays until the summary is written.
      if (!(await loadLocal({ ...config, model_path: choice.model }))) return;
    }
    const next = settingsOf(config, run.view(id).session?.choice, choice);
    const done = await run.view(id).compact(next.model);
    // Failed: the model stays, or the next message would send the whole conversation to the new one.
    if (!done) return;
    if (!(await keepModel(id, next))) return;
    toast(
      "success",
      done.summarized_messages > 0
        ? `Conversation résumée : environ ${formatNumber(done.before)} tokens ramenés à ${formatNumber(done.after)}. Elle continue avec ${choiceLabel(choice)}.`
        : `Conversation déjà courte, gardée telle quelle. Elle continue avec ${choiceLabel(choice)}.`,
    );
  };

  const openPath = useCallback(
    async (path: string, id: string | null) => {
      try {
        const info = await api.localPathInfo(path, id);
        if (!info.dangerous) {
          await api.openLocalPath(path, id);
          return;
        }
        setConfirmation({
          title: `Ouvrir « ${info.name} » ?`,
          body: "Ce type de fichier peut exécuter du code. Ouvre-le seulement si tu as confiance dans son contenu.",
          confirmLabel: "Ouvrir le fichier",
          danger: true,
          onConfirm: () =>
            void api
              .openLocalPath(path, id, true)
              .catch((cause) => toast("error", errorMessage(cause))),
        });
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [toast],
  );
  /** Pictures, sounds and code show here, the rest opens with its own application. */
  const showPath = useCallback(
    (path: string, id: string | null) => {
      const here = isMedia(path) || (languageOf(path) !== null && !isPage(path));
      if (!here) return void openPath(path, id);
      setOpened({ path, sessionId: id });
      setPanel("files");
    },
    [openPath],
  );
  // One function per conversation, the same at each render: the messages already
  // on screen are drawn again when it changes.
  const shown = panes.join(" ");
  // With many conversations side by side, the one that opens can be out of sight.
  // Not under the pointer: what is being clicked must not move.
  useEffect(() => {
    if (panesRef.current?.matches(":hover") && !dropped.current) return;
    dropped.current = false;
    const pane = panesRef.current?.querySelector(".is-focused");
    pane?.scrollIntoView?.({ inline: "nearest", block: "nearest" });
  }, [shown, currentId]);
  const openPathIn = useMemo(
    () =>
      Object.fromEntries(
        shown.split(" ").map((id) => [id, (path: string) => showPath(path, id || null)]),
      ),
    [shown, showPath],
  );

  // The backend renames a project's settings along with its conversations.
  const reloadConfig = useCallback(async () => setConfig(await api.getConfig()), []);
  // The agent changed the settings itself, the MCP servers for one: read them again.
  useEffect(() => {
    const subscription = listen("agion://config", () => void reloadConfig().catch(() => undefined));
    return () => void subscription.then((unlisten) => unlisten());
  }, [reloadConfig]);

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

  /** Checkpoint: the conversation and its files as they were before a message, given back to edit. */
  const rewind = async (id: string, message: Message) => {
    let undo: Undo;
    try {
      undo = undoOf(await api.listBackups(), id, message.created_at, Infinity);
    } catch (cause) {
      return toast("error", errorMessage(cause));
    }
    const { entries, partial, overwrites } = undo;
    const goBack = async () => {
      try {
        // The files first: if one fails, the conversation still tells what was done.
        for (const entry of entries) await api.undoBackup(entry.id);
        run.rewound(await api.rewindSession(id, message.id));
        const files = message.meta?.attachments ?? [];
        setDrafts((previous) => ({
          ...previous,
          [id]: [message.content, previous[id]].filter(Boolean).join("\n"),
        }));
        setPending((previous) => ({ ...previous, [id]: [...files, ...(previous[id] ?? [])] }));
        await editSessions();
        toast("success", "Retour effectué. Ton message est dans la zone de saisie.");
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
      setRevision((value) => value + 1);
    };
    setConfirmation({
      title: "Revenir à ce message ?",
      body: [
        "Ce message et tout ce qui suit quittent la conversation, sans retour possible. Le texte revient dans la zone de saisie.",
        entries.length > 0 &&
          "Les fichiers modifiés depuis reviennent à leur état d'avant. Ce que tu y as changé toi-même depuis est perdu aussi.",
        overwrites &&
          "Une autre conversation a modifié les mêmes fichiers depuis : ses changements partent avec.",
        partial &&
          "Ce qu'une commande a changé, ou un fichier trop gros pour être sauvegardé, reste en place.",
      ]
        .filter(Boolean)
        .join(" "),
      confirmLabel: "Revenir ici",
      danger: true,
      onConfirm: () => void goBack(),
    });
  };

  /** The same start in a copy, with the message to write again; nothing changes here. */
  const branch = async (id: string, message: Message) => {
    const copy = await duplicate(id, message.id);
    if (!copy) return;
    setDrafts((previous) => ({ ...previous, [copy]: message.content ?? "" }));
    const files = message.meta?.attachments ?? [];
    if (files.length > 0) {
      const paths = files.map((file) => file.path);
      await attach(copy, (id) => api.addAttachments(id, paths));
    }
  };

  /** Gives a conversation its own copy of the repository, or takes it back to the folder. */
  const toggleWorktree = (id: string, own: Session["worktree"]) => {
    if (!own) {
      setConfirmation({
        title: "Travailler dans une copie git ?",
        body: "Cette conversation reçoit son propre dossier, sur une nouvelle branche partie du dernier commit. Ce qui n'est pas dans un commit n'y est pas, ni les dépendances installées (node_modules…).",
        confirmLabel: "Créer la copie",
        onConfirm: () =>
          void editSessions(api.startWorktree(id)).then(
            (done) => done && toast("success", "La conversation travaille dans sa copie."),
          ),
      });
      return;
    }
    setConfirmation({
      title: "Quitter la copie git ?",
      body: `La conversation revient dans le dossier du projet et la copie est supprimée. Les commits restent sur la branche ${own.branch}. S'il reste des modifications sans commit, rien n'est supprimé.`,
      confirmLabel: "Quitter la copie",
      onConfirm: () =>
        void editSessions(api.leaveWorktree(id)).then(
          (done) => done && toast("success", `Le travail reste sur la branche ${own.branch}.`),
        ),
    });
  };

  /** Undoes what a request did to the files, the latest operation first. */
  const undoWork = useCallback(
    ({ entries, partial, overwrites }: Undo) => {
      const undoAll = async () => {
        try {
          for (const entry of entries) await api.undoBackup(entry.id);
          toast(
            "success",
            partial
              ? "Fichiers remis comme avant. Ce qu'une commande a changé reste en place."
              : "Fichiers remis comme avant.",
          );
        } catch (cause) {
          toast("error", errorMessage(cause));
        }
        setRevision((value) => value + 1);
      };
      setConfirmation({
        title: "Annuler ces modifications ?",
        body: [
          "Les fichiers reviennent à leur état d'avant ta demande. Ce que tu y as changé toi-même depuis est perdu aussi.",
          overwrites &&
            "Une autre demande a modifié les mêmes fichiers depuis : ses changements partent avec.",
          partial &&
            "Ce qu'une commande a changé, ou un fichier trop gros pour être sauvegardé, reste en place.",
        ]
          .filter(Boolean)
          .join(" "),
        confirmLabel: "Annuler les modifications",
        danger: true,
        onConfirm: () => void undoAll(),
      });
    },
    [toast, setRevision],
  );
  const showPage = useCallback((next: string) => {
    setPage(next);
    setPanel("page");
  }, []);

  const startServer = useCallback(() => {
    api.serverStart().catch((cause) => {
      toast("error", errorMessage(cause));
      setServerOpen(true);
    });
  }, [toast]);

  /** Shows what the conversation consumed: tokens, cache, cost. */
  const showStats = async (id: string) => {
    const { session } = run.view(id);
    if (!session) return;
    const cost = await api.getSessionCost(id).catch(() => null);
    const tokens = sessionTokens(cost, session.usage);
    const sent = tokens.input + tokens.cached;
    const share = sent > 0 ? Math.round((tokens.cached / sent) * 100) : 0;
    const spent = sessionCostFigure(cost);
    const turns = session.messages.filter((message) => message.role === "user").length;
    const parts = [
      `${turns} ${turns > 1 ? "messages" : "message"}`,
      `${formatNumber(sent)} entrée (dont ${formatNumber(tokens.cached)} en cache, ${share} %)`,
      `${formatNumber(tokens.output)} sortie`,
    ];
    if (spent) parts.push(spent.value);
    toast("info", `Conversation : ${parts.join(" · ")}`);
  };

  /** Summarises the conversation now, with the model it uses. */
  const compactNow = async (id: string, focus: string) => {
    if (!config) return;
    const { session, running } = run.view(id);
    if (running) {
      toast("error", "Une réponse est en cours : attends la fin pour compacter.");
      return;
    }
    const own = settingsOf(config, session?.choice);
    const done = await run.view(id).compact(own.model, focus || undefined);
    if (!done) return;
    toast(
      "success",
      done.summarized_messages > 0
        ? `Conversation résumée : environ ${formatNumber(done.before)} tokens ramenés à ${formatNumber(done.after)}.`
        : "Conversation déjà courte, gardée telle quelle.",
    );
  };

  /** Changes the model of one conversation, by name. */
  const switchModel = async (id: string, query: string) => {
    if (!config) return;
    const own = settingsOf(config, run.view(id).session?.choice);
    const needle = query.trim().toLowerCase();
    if (!needle) {
      toast("info", `Model de cette conversation : ${activeModelName(own)}.`);
      return;
    }
    const all = modelGroups(config, apiModels, models).flatMap((group) => group.models);
    const named = (choice: ModelChoice) => `${choiceLabel(choice)} ${choice.model}`.toLowerCase();
    const choice =
      all.find(
        (item) => choiceLabel(item).toLowerCase() === needle || item.model.toLowerCase() === needle,
      ) ?? all.find((item) => named(item).includes(needle));
    if (!choice) {
      toast("error", `Aucun model ne correspond à « ${query} ».`);
      return;
    }
    if (await selectModel(id, choice)) {
      toast("success", `Model de cette conversation : ${choiceLabel(choice)}.`);
    }
  };

  /** Changes the effort of one conversation, by name or by its first letters. */
  const switchEffort = async (id: string, query: string) => {
    if (!config) return;
    const own = settingsOf(config, run.view(id).session?.choice);
    const levels = effortsOf(own, apiModels);
    const current = own.agent.reasoning_effort;
    const label = (level: string) => EFFORTS.find((item) => item.id === level)?.label ?? level;
    const needle = query.trim().toLowerCase();
    if (!needle) {
      toast("info", `Effort : ${label(current)}. Niveaux : ${levels.join(", ")}.`);
      return;
    }
    const found =
      EFFORTS.find((item) => item.id === needle || item.label.toLowerCase() === needle)?.id ??
      levels.find((level) => level.startsWith(needle));
    if (!found || !levels.includes(found)) {
      toast(
        "error",
        `Niveau inconnu pour ce model : « ${query} ». Disponibles : ${levels.join(", ")}.`,
      );
      return;
    }
    if (await keepModel(id, { ...own, agent: { ...own.agent, reasoning_effort: found } })) {
      toast("success", `Effort : ${label(found)}.`);
    }
  };

  /** A slash command that acts on the conversation without sending a message. True when it did. */
  const runCommand = (id: string, text: string): boolean => {
    const [word, ...rest] = text.split(/\s+/);
    const command = word.toLowerCase();
    const arg = rest.join(" ").trim();
    if (command === "/help") {
      setHelpOpen(true);
      return true;
    }
    if (command === "/stats") {
      void showStats(id);
      return true;
    }
    if (command === "/compact") {
      void compactNow(id, arg);
      return true;
    }
    if (command === "/model") {
      void switchModel(id, arg);
      return true;
    }
    if (command === "/effort") {
      void switchEffort(id, arg);
      return true;
    }
    if (command === "/goal" && !arg) {
      const goal = run.view(id).session?.goal;
      toast(
        "info",
        goal
          ? `Objectif : ${goal}`
          : "Aucun objectif défini. Écris /goal <objectif> pour en fixer un.",
      );
      return true;
    }
    return false;
  };

  const send = (id: string) => {
    const text = (drafts[id] ?? "").trim();
    const files = pending[id] ?? [];
    if (!text && files.length === 0) return;
    // Commands that act on the conversation without sending a message.
    if (text.startsWith("/") && files.length === 0 && runCommand(id, text)) {
      setDrafts((previous) => ({ ...previous, [id]: "" }));
      return;
    }
    setDrafts((previous) => ({ ...previous, [id]: "" }));
    setPending((previous) => ({ ...previous, [id]: [] }));
    post(id, text, files);
  };

  const post = (id: string, text: string, files: Attachment[]) => {
    const { session, running, send } = run.view(id);
    // The settings ask for an effort its model does not have: what the menu
    // shows is what is sent.
    const own = config && settingsOf(config, session?.choice);
    const asked = session?.choice?.effort ?? config?.agent.reasoning_effort;
    const fits = running || !own || own.agent.reasoning_effort === asked;
    void (fits ? Promise.resolve(true) : keepModel(id, own))
      .then((kept) => kept && send(text, files))
      .then((sent) => {
        if (sent) return;
        // Refused before it was stored: give the text and files back unless new ones came.
        setDrafts((previous) => (previous[id] ? previous : { ...previous, [id]: text }));
        setPending((previous) => (previous[id]?.length ? previous : { ...previous, [id]: files }));
      });
  };

  // A run that ended before taking the messages written to it: they go back to
  // the composer, with their files, so nothing is lost.
  useEffect(() => {
    for (const id of panes) {
      const { running, queued } = run.view(id);
      if (running || queued.length === 0) continue;
      const texts = queued.map((item) => item.text).filter(Boolean);
      const files = queued.flatMap((item) => item.attachments);
      setDrafts((previous) => ({
        ...previous,
        [id]: [previous[id], ...texts].filter(Boolean).join("\n"),
      }));
      setPending((previous) => ({ ...previous, [id]: [...(previous[id] ?? []), ...files] }));
      run.dropQueued(id);
    }
  });

  /** Copies files next to a conversation, then lists them under its draft. */
  const attach = async (id: string | null, adding: (id: string) => Promise<Attachment[]>) => {
    if (!id) return;
    try {
      const added = await adding(id);
      setPending((previous) => ({ ...previous, [id]: [...(previous[id] ?? []), ...added] }));
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  };
  const dropping = useFileDrop(
    (paths, over) => void attach(over ?? currentId, (id) => api.addAttachments(id, paths)),
  );

  useShortcuts({
    k: () => setPaletteOpen((value) => !value),
    n: () => void newChat(),
    ",": () => config && setSettingsTab(modelsTab(config)),
    b: () => setSidebarHidden((value) => !value),
    j: () => currentId && toggleTerminal(currentId),
  });

  if (!config || !mine) {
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

  const usesApi = mine.model.provider === "api";

  /** Why a conversation with these settings cannot send, null when it can, and how to fix it. */
  const readiness = (own: Config) => {
    const usesApi = own.model.provider === "api";
    const settings = { action: "Ouvrir les réglages", run: () => setSettingsTab("models") };
    if (usesApi && !activeProfile(own)) {
      return {
        blocked: "Choisis un autre model pour écrire",
        notice: { text: "La connexion de cette conversation n'existe plus.", ...settings },
      };
    }
    if (!usesApi && own.model_path && own.model_path !== config.model_path) {
      const model = own.model_path;
      return {
        blocked: "Charge son model, ou choisis-en un autre, pour écrire",
        notice: {
          text: `Cette conversation utilise ${activeModelName(own)}, qui n'est pas chargé.`,
          action: "Charger ce model",
          run: () => void loadLocal({ ...config, model_path: model }),
        },
      };
    }
    if (isModelMissing(own, appInfo)) {
      return usesApi
        ? {
            blocked: "Complète le profil API dans les réglages pour écrire",
            notice: {
              text: "Le profil API est incomplet : il manque l'adresse ou le model.",
              ...settings,
            },
          }
        : {
            blocked: "Choisis un model dans les réglages pour écrire",
            notice: { text: "Aucun model local n'est sélectionné.", ...settings },
          };
    }
    // An unloaded model comes back with the message itself.
    if (usesApi || server?.state === "running") return { blocked: null, notice: null };
    if (server?.state === "starting")
      return { blocked: "Le model charge, encore un instant", notice: null };
    const blocked = server?.unloaded ? null : "Démarre le serveur local pour écrire";
    if (server?.state === "error") {
      const text = "Le serveur local s'est arrêté sur une erreur.";
      return {
        blocked,
        notice: { text, action: "Voir le détail", run: () => setServerOpen(true) },
      };
    }
    if (server?.state === "stopped") {
      const text = "Le serveur local est arrêté.";
      return { blocked, notice: { text, action: "Démarrer le serveur", run: startServer } };
    }
    return { blocked, notice: null };
  };

  /** The conversation's own folder, else its project's, else the settings'. */
  const workspaceOf = (session: Session | null) => {
    const project = config.projects.find((item) => item.name === session?.collection);
    return session?.workspace ?? (project?.workspace || config.agent.workspace);
  };
  // Grouped in the order they show; conversations appear only once something is typed.
  const actions: PaletteAction[] = [
    {
      id: "new",
      group: "Conversation",
      label: "Travailler dans un dossier",
      hint: shortcut("N"),
      run: () => void newChat(),
    },
    {
      id: "new-chat",
      group: "Conversation",
      label: "Discuter librement, sans dossier",
      run: () => void newChat(undefined, true),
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
              void applyConfig((current) => ({
                ...current,
                agent: { ...current.agent, plan_mode: !current.agent.plan_mode },
              })),
          },
        ]),
    ...(currentId && !running && run.messages.length > 0
      ? [
          {
            id: "duplicate",
            group: "Conversation",
            label: "Dupliquer la conversation",
            run: () => void duplicate(currentId),
          },
        ]
      : []),
    ...(currentId && session && !session.chat && !running
      ? [
          {
            id: "worktree",
            group: "Conversation",
            label: session.worktree ? "Quitter la copie git" : "Travailler dans une copie git",
            run: () => toggleWorktree(currentId, session.worktree),
          },
        ]
      : []),
    {
      id: "undo",
      group: "Conversation",
      label: "Annuler la dernière modification de fichier",
      run: () => void undo(),
    },
    ...(session?.chat
      ? []
      : [
          {
            id: "workspace",
            group: "Conversation",
            label: "Ouvrir le dossier de travail",
            run: () => void openPath(workspaceOf(session), currentId),
          },
        ]),
    ...(currentId
      ? [
          {
            id: "terminal",
            group: "Affichage",
            label: terminals.includes(currentId) ? "Masquer le terminal" : "Ouvrir un terminal",
            hint: shortcut("J"),
            run: () => toggleTerminal(currentId),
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
      label: "Choisir les tools de l'agent",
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

  /** One conversation on screen: its bar, its messages, where to write. */
  const { runs } = run;
  const viewOf = run.view;
  const pane = (id: string | null, index: number) => {
    const run = viewOf(id);
    const { session, running } = run;
    const own = settingsOf(config, session?.choice);
    const { blocked, notice: problem } = readiness(own);
    const claude = own.model.provider === "api" && isClaudeCode(own, own.model.active_profile);
    const cold = !running && claude ? coldTokens(session, Date.now()) : 0;
    const model = activeProfile(own)?.model;
    // The setup problem comes first: nothing can be sent before it is fixed.
    const notice =
      problem ??
      (id && cold && model
        ? {
            text: `En pause depuis plus d'une heure : ton prochain message fera relire environ ${formatNumber(cold)} tokens au prix fort.`,
            action: "Résumer d'abord",
            run: () => void compactTo(id, { profile: own.model.active_profile, model }),
          }
        : null);
    const empty = run.messages.length === 0 && !running && !run.error;
    // An empty conversation centres the greeting and the composer.
    return (
      <main
        data-session={id}
        style={paneSizes.style(index)}
        className={cn("main", empty && "is-empty", id === currentId && "is-focused")}
        // The side panel, the shortcuts and the search act on the conversation used last.
        onPointerDownCapture={() => focus(id)}
        onFocusCapture={() => focus(id)}
      >
        {empty && <Season />}
        <Topbar
          title={session?.title ?? "Agion"}
          renameDisabled={running}
          onRename={(title) => id && void editSessions(api.renameSession(id, title))}
          onToggleSidebar={index === 0 ? () => setSidebarHidden((value) => !value) : undefined}
          panel={panel}
          onPanel={index === panes.length - 1 || !id ? setPanel : undefined}
          hasPage={id === currentId && pages.length > 0}
          onTerminal={id ? () => toggleTerminal(id) : undefined}
          terminal={id !== null && terminals.includes(id)}
          onSeparate={id && panes.length > 1 ? () => separate(id) : undefined}
          progress={running ? run.progress : null}
          chat={session?.chat}
          workspace={workspaceOf(session)}
          workspaces={workspaces}
          onWorkspaceChange={(path) => id && void changeWorkspace(id, path)}
          onPickWorkspace={() => id && void pickWorkspace(id)}
          branch={session?.worktree?.branch}
          onWorktree={id && session ? () => toggleWorktree(id, session.worktree) : undefined}
        >
          {config.ui.token_counter && (
            <TokenCounter
              sessionId={id}
              usage={session?.usage}
              revision={`${run.messages.length} ${session?.updated_at} ${running}`}
              messages={run.messages}
              context={run.context}
            />
          )}
          {config.ui.cache_meter && (
            <CacheMeter
              life={cacheLife(own)}
              // Last touched by an answer or a tool: a message alone reads nothing yet.
              since={lastRead(run.messages)}
              running={running}
              tokens={run.context?.tokens ?? session?.claude?.tokens ?? null}
              budget={run.context?.budget ?? null}
            />
          )}
        </Topbar>

        <MediaSession.Provider value={id}>
          <Thread
            sessionId={id}
            messages={run.messages}
            live={run.live}
            agents={run.agents}
            running={running}
            waiting={Boolean(run.approval)}
            activity={run.activity}
            error={run.error}
            revision={revision}
            onOpenPath={openPathIn[id ?? ""]}
            onShowPage={showPage}
            onUndo={undoWork}
            onRewind={id ? (message) => void rewind(id, message) : undefined}
            onBranch={id ? (message) => void branch(id, message) : undefined}
            onRegenerate={run.regenerate}
            onDismissError={() => run.setError(null)}
            empty={<EmptyState chat={session?.chat} />}
          />
        </MediaSession.Provider>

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
          value={id ? (drafts[id] ?? "") : ""}
          onChange={(text) => id && setDrafts((previous) => ({ ...previous, [id]: text }))}
          onSend={() => id && send(id)}
          onStop={() => void run.stop()}
          running={running}
          focused={id === currentId}
          blocked={blocked}
          chat={session?.chat}
          goal={session?.goal ?? null}
          onClearGoal={() => id && void editSessions(api.setSessionGoal(id, null))}
          sessionId={id}
          workspace={session && !session.chat ? workspaceOf(session) : null}
          title={run.messages.length > 0 ? (session?.title ?? null) : null}
          notice={notice}
          config={own}
          onAgentChange={(patch) => {
            // The effort belongs to the conversation, the rest to the app.
            if (patch.reasoning_effort) {
              if (id) void keepModel(id, { ...own, agent: { ...own.agent, ...patch } });
            } else {
              void applyConfig((current) => ({
                ...current,
                agent: { ...current.agent, ...patch },
              }));
            }
          }}
          apiModels={apiModels}
          localModels={models}
          onModelChange={(choice) => id && void selectModel(id, choice)}
          onCompact={
            id && run.messages.length > 0 ? (choice) => void compactTo(id, choice) : undefined
          }
          onOpenSettings={setSettingsTab}
          context={run.messages.length > 0 ? run.context : null}
          elsewhere={blockingRun(runs, sessions, id, config, session?.choice)}
          queued={run.queued.map((item) => item.text || "Pièces jointes")}
          onError={(message) => toast("error", message)}
          onOpenSession={selectSession}
          attachments={id ? (pending[id] ?? []) : []}
          onAttachFiles={(paths) => void attach(id, (id) => api.addAttachments(id, paths))}
          onAttachData={(name, data) =>
            void attach(id, async (id) => [await api.addAttachmentData(id, name, data)])
          }
          onRemoveAttachment={(path) =>
            id &&
            setPending((previous) => ({
              ...previous,
              [id]: (previous[id] ?? []).filter((file) => file.path !== path),
            }))
          }
          dropping={dropping !== false && (dropping ?? currentId) === id}
        />
        {empty && (
          <div className="home">
            <Starters
              // They ask for work on a folder.
              starters={session?.chat ? [] : config.ui.starters}
              onPick={(text) => id && setDrafts((previous) => ({ ...previous, [id]: text }))}
            />
            <Home sessions={sessions} runs={runs} currentId={id} onOpen={selectSession} />
          </div>
        )}
        {id && terminals.includes(id) && (
          <Suspense fallback={null}>
            <TerminalPanel
              key={id}
              sessionId={id}
              folder={session?.chat ? "Ton dossier personnel" : workspaceOf(session)}
              onHide={() => setTerminals((shown) => shown.filter((other) => other !== id))}
            />
          </Suspense>
        )}
      </main>
    );
  };

  return (
    <div
      className={cn(
        "app",
        sidebarHidden && "is-sidebar-hidden",
        panel && "has-panel",
        panes.length > 1 && "is-split",
      )}
      data-width={config.ui.chat_width}
    >
      <Sidebar
        sessions={sessions}
        currentId={currentId}
        splits={splits}
        onDrag={startDrag}
        onBeside={(id) => void openBeside(id, panes.length)}
        onSeparate={separate}
        runs={run.runs}
        server={usesApi ? null : server}
        today={today}
        serviceName={usesApi ? (activeProfile(mine)?.name ?? null) : null}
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
        onNewChat={() => void newChat(undefined, true)}
        onSelect={selectSession}
        onDelete={(targets) => {
          const many = targets.length > 1;
          setConfirmation({
            title: many
              ? `Supprimer ces ${targets.length} conversations ?`
              : "Supprimer cette conversation ?",
            body: `${targets.length > 5 ? "Les conversations sélectionnées" : enumeration.format(targets.map((target) => `« ${target.title} »`))} ${many ? "seront supprimées" : "sera supprimée"} définitivement. Les fichiers créés par l'agent restent en place. Une copie git disparaît avec sa conversation, sauf s'il y reste des modifications sans commit.`,
            confirmLabel: many
              ? `Supprimer ${targets.length} conversations`
              : "Supprimer la conversation",
            danger: true,
            onConfirm: () => void deleteSessions(targets.map((target) => target.id)),
          });
        }}
        onDuplicate={(id) => void duplicate(id)}
        onRename={(id, title) => void editSessions(api.renameSession(id, title))}
        onMove={(ids, collection) =>
          void editSessions(...ids.map((id) => api.setSessionCollection(id, collection)))
        }
        onPin={(ids, pinned) =>
          void editSessions(...ids.map((id) => api.setSessionPinned(id, pinned)))
        }
        onColor={(id, color) => void editSessions(api.setSessionColor(id, color))}
        onOpenProject={setProjectOpen}
        onNewInProject={(name) => void newChat(name)}
        onOpenSettings={() => setSettingsTab(modelsTab(config))}
        onOpenServer={() => setServerOpen(true)}
      />

      <div className="panes" ref={panesRef}>
        {(panes.length > 0 ? panes : [null]).map((id, index) => (
          // By place, not by conversation: a new one must not take the focus from the list.
          <Fragment key={index}>
            {index > 0 && (
              <div
                className="pane-edge"
                role="separator"
                aria-orientation="vertical"
                aria-label="Largeur de la conversation de gauche"
                title="Glisse pour changer la largeur, double-clique pour les égaliser"
                tabIndex={0}
                {...paneSizes.edge(index - 1)}
              />
            )}
            {pane(id, index)}
          </Fragment>
        ))}
      </div>
      {drag?.slot && (
        <div
          className="drop-side"
          style={{ left: drag.slot.left, width: drag.slot.width }}
          aria-hidden
        >
          Ouvrir ici
        </div>
      )}
      {drag && (
        <div
          className="drag-label"
          ref={dragLabel}
          style={{ translate: `${drag.x}px ${drag.y}px` }}
        >
          {drag.title}
        </div>
      )}

      {panel === "page" && (
        <LivePanel
          pages={pages}
          page={page && pages.includes(page) ? page : pages[0]}
          onPage={setPage}
          sessionId={currentId}
          changes={`${changesIn(run.messages)} ${revision}`}
          running={running}
          onClose={() => setPanel(null)}
        />
      )}
      {panel && panel !== "page" && (
        <MediaSession.Provider value={currentId}>
          <SidePanel
            kind={panel}
            opened={opened}
            messages={run.messages}
            stats={stats}
            revision={revision}
            sessionId={currentId}
            workspace={session?.workspace ?? null}
            onClose={() => setPanel(null)}
            onOpenPath={(path) => void openPath(path, currentId)}
            onUndo={() => void undo()}
            onAnnotate={(text) => currentId && post(currentId, text, [])}
            onUndoBackup={undoBackup}
          />
        </MediaSession.Provider>
      )}

      {settingsTab && (
        <SettingsDialog
          config={config}
          initialTab={settingsTab}
          models={models}
          apiModels={apiModels}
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

      {config.model.provider === "local" &&
        isModelMissing(config, appInfo) &&
        !onboardingSkipped &&
        !settingsTab && (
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
              body: "Ses conversations restent, hors de tout projet. Ses instructions et son dossier sont oubliés.",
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
      {helpOpen && (
        <Dialog label="Commandes" onClose={() => setHelpOpen(false)} className="project">
          <h2>Commandes</h2>
          <p className="project__lead">
            Tape / dans la zone de saisie pour les retrouver, ou @ pour un fichier.
          </p>
          <ul className="commands">
            {COMMANDS.map(([command, description]) => (
              <li key={command}>
                <code>{command}</code>
                <span>{description}</span>
              </li>
            ))}
          </ul>
          <div className="dialog__actions">
            <button
              type="button"
              className="button button--primary"
              onClick={() => setHelpOpen(false)}
            >
              Fermer
            </button>
          </div>
        </Dialog>
      )}

      <ToastStack toasts={toasts} onDismiss={dismissToast} />
    </div>
  );
}
