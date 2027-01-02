import { Fragment, Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type {
  Message,
  Config,
  Attachment,
  ProjectConfig,
  Session,
  SessionSummary,
  SettingsTab,
  Quote,
} from "./lib/types";
import { configureSpeech } from "./lib/speech";
import { api, errorMessage } from "./lib/api";
import { activeProfile, cn, formatMoment, formatNumber } from "./lib/format";
import { told } from "./lib/i18n";
import { effortsOf, fitEffort } from "./lib/efforts";
import {
  LOCAL,
  fullLabel,
  configOf,
  agentOf,
  programOf,
  modelsTab,
  sessionModel,
  withModel,
  type ModelChoice,
} from "./lib/models";
import { blockingRun, cacheLife, coldTokens, lastRead } from "./lib/runs";
import { isModelMissing, readiness } from "./lib/readiness";
import { languageOf } from "./lib/lines";
import { changesIn, isMedia, isPage, pagesOf } from "./lib/work";
import { useApiModels } from "./hooks/useApiModels";
import { useFileDrop } from "./hooks/useFileDrop";
import { useRunNotifications } from "./hooks/useRunNotifications";
import { usePaneSizes } from "./hooks/usePaneSizes";
import { useSessionDrag } from "./hooks/useSessionDrag";
import { useSessions } from "./hooks/useSessions";
import { useDrafts } from "./hooks/useDrafts";
import { useShortcuts } from "./hooks/useShortcuts";
import { useZoom } from "./hooks/useZoom";
import { referencesFor, withQuotes } from "./lib/quotes";
import { noteModel } from "./lib/recentModels";
import { useTheme } from "./hooks/useTheme";
import { useCredit } from "./hooks/useCredit";
import { useTodayUsage } from "./hooks/useTodayUsage";
import { useBackend } from "./hooks/useBackend";
import { useCommands } from "./hooks/useCommands";
import { useUndo } from "./hooks/useUndo";
import { useToasts } from "./hooks/useToasts";
import { Composer } from "./components/chat/Composer";
import { MediaSession } from "./components/chat/Media";
import { agentActions } from "./components/overlays/agentActions";
import { EmptyState, Starters } from "./components/chat/EmptyState";
import { Season } from "./components/chat/Season";
import { Home } from "./components/chat/Home";
import { ApprovalCard } from "./components/chat/ApprovalCard";
import { Lightbox } from "./components/chat/Lightbox";
import { PictureMenu } from "./components/chat/PictureMenu";
import { PlanPanel } from "./components/chat/PlanPanel";
import { Thread } from "./components/chat/Thread";
import { Sidebar } from "./components/layout/Sidebar";
import { LivePanel } from "./components/layout/LivePanel";
import { SidePanel, type ConversationStats } from "./components/layout/SidePanel";
import { CacheMeter } from "./components/layout/CacheMeter";
import { TokenCounter } from "./components/layout/TokenCounter";
import { Topbar, type SidePanelKind } from "./components/layout/Topbar";
import { CommandPalette, type PaletteAction } from "./components/overlays/CommandPalette";
import { RESUME_AGENT, paletteActions } from "./components/overlays/paletteActions";
import { CompareForm, ComparisonDialog } from "./components/overlays/Compare";
import { PassageBanner } from "./components/layout/PassageBanner";
import { ResumeChoice, type Resumed } from "./components/overlays/ResumeChoice";
import { Onboarding } from "./components/overlays/Onboarding";
import { ServerPanel } from "./components/overlays/ServerPanel";
import { ToastStack } from "./components/overlays/Toast";
import { SettingsDialog } from "./components/settings/SettingsDialog";
import { VOICE_NEEDS, type VoiceNeed } from "./lib/voiceNeeds";
import { ConfirmDialog, type Confirmation } from "./components/ui/ConfirmDialog";
import { Dialog } from "./components/ui/Dialog";
import { UsageCard } from "./components/chat/UsageCard";
import { QuitDialog } from "./components/overlays/QuitDialog";
import { ProjectDialog } from "./components/overlays/ProjectDialog";
import { ShortcutsDialog } from "./components/overlays/ShortcutsDialog";
import { toldByAgion } from "./lib/agents";

type AgentRun = ReturnType<typeof useSessions>["run"];

/** What `/help` lists. */
const COMMANDS: Array<[string, string]> = [
  ["/goal <objectif>", "Fixe l'objectif de la conversation ; /goal off l'efface."],
  ["/compare <demande>", "Donne la même demande à plusieurs models et compare leurs réponses."],
  ["/compact [focus]", "Résume la conversation pour la raccourcir."],
  ["/model <nom>", "Change le model de cette conversation."],
  ["/effort <niveau>", "Change l'effort (low, medium, high, max…)."],
  ["/plan <demande>", "Lance la demande en plan mode, sans rien modifier."],
  ["/usage", "Tokens, coût et context de la conversation, quota ou crédit du compte (ou /stats)."],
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

/** Loaded at the first terminal: most conversations never open one. */
const TerminalPanel = lazy(() => import("./components/chat/TerminalPanel"));

/** The panel on the right of a conversation: each one has its own. */
interface Side {
  panel: SidePanelKind | null;
  /** File to show in the files panel, and its conversation. */
  opened: { path: string; sessionId: string | null } | null;
  /** Page picked for the live panel; without it, the best one of the conversation. */
  page: string | null;
}
const NO_SIDE: Side = { panel: null, opened: null, page: null };

export default function App() {
  const [fatal, setFatal] = useState<string | null>(null);

  const [settingsTab, setSettingsTab] = useState<SettingsTab | null>(null);
  /** The setting to show in that tab, for the time the settings are open. */
  const [setting, setSetting] = useState<string | null>(null);
  useEffect(() => {
    if (!settingsTab) setSetting(null);
  }, [settingsTab]);
  const [serverOpen, setServerOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  /** Conversations of the other agents to pick from, while their list is open. */
  /** A passage to quote in a conversation the user chooses. */
  const [quoting, setQuoting] = useState<{ from: string; quote: Quote } | null>(null);
  /** The message to show once its conversation is on screen. */
  const [arriving, setArriving] = useState<{ session: string; message: string } | null>(null);
  const [agentFound, setAgentFound] = useState<PaletteAction[] | null>(null);
  /** The form of a comparison to start, and the comparison on screen. */
  const [comparing, setComparing] = useState<{ id: string | null; prompt: string } | null>(null);
  const [comparison, setComparison] = useState<string | null>(null);
  const [helpOpen, setHelpOpen] = useState(false);
  const [onboardingSkipped, setOnboardingSkipped] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  const [sidebarHidden, setSidebarHidden] = useState(
    () => localStorage.getItem("agion-sidebar") === "hidden",
  );
  useEffect(() => {
    localStorage.setItem("agion-sidebar", sidebarHidden ? "hidden" : "shown");
  }, [sidebarHidden]);
  const zoom = useZoom();
  /** Search in a conversation, while it is open. `asked` is 0 when the list opened it. */
  const [finding, setFinding] = useState<{ id: string; query: string; asked: number } | null>(null);
  /** When `/usage` was last asked for, by conversation. */
  const [usageAt, setUsageAt] = useState<Record<string, number | null>>({});
  /** Conversations showing their terminal. */
  const [terminals, setTerminals] = useState<string[]>([]);
  const hideTerminal = (id: string) =>
    setTerminals((shown) => shown.filter((other) => other !== id));
  const toggleTerminal = (id: string) =>
    setTerminals((shown) =>
      shown.includes(id) ? shown.filter((other) => other !== id) : [...shown, id],
    );
  const [sides, setSides] = useState<Record<string, Side>>({});
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  // Stable: a new one would draw every answer again.
  const askVoice = useCallback((need: VoiceNeed) => {
    const { title, body, setting: wanted } = VOICE_NEEDS[need];
    setConfirmation({
      title,
      body,
      confirmLabel: "Ouvrir les réglages",
      onConfirm: () => {
        setSetting(wanted);
        setSettingsTab("voice");
      },
    });
  }, []);
  /** Name of the project whose settings are open. */
  const [projectOpen, setProjectOpen] = useState<string | null>(null);

  const { toasts, push: toast, dismiss: dismissToast, act, hold } = useToasts();
  const {
    config,
    setConfig,
    appInfo,
    server,
    models,
    update,
    load,
    reloadConfig,
    applyConfig,
    saveSettings,
    loadLocal,
    setModels,
    setAppInfo,
  } = useBackend(toast);
  const {
    run,
    sessions,
    currentId,
    panes,
    splits,
    focus,
    openBeside,
    duplicate,
    importAgent,
    separate,
    revision,
    setRevision,
    start,
    newChat,
    selectSession,
    deleteSessions,
    endComparison,
    workspaces,
    changeWorkspace,
    pickWorkspace,
    editSessions,
  } = useSessions(toast, config?.agent.workspace);
  const {
    drafts,
    setDrafts,
    pending,
    setPending,
    quotes,
    setQuotes,
    deleted: deletedDrafts,
    adopt,
  } = useDrafts(sessions.map((item) => item.id));
  const { session, running } = run;
  // Side by side, the panel stays that of the conversation it was opened for: going
  // from one to the other would open and close it, and change the width of them all.
  const [sideOf, setSideOf] = useState(currentId);
  const sideId = sideOf !== null && panes.includes(sideOf) ? sideOf : currentId;
  if (sideOf !== sideId) setSideOf(sideId);
  const beside = run.view(sideId);
  const stats = conversationStats(beside);
  const { panel, opened, page } = sides[sideId ?? ""] ?? NO_SIDE;
  const changeSide = useCallback((id: string | null, change: Partial<Side>) => {
    const key = id ?? "";
    setSides((all) => ({ ...all, [key]: { ...(all[key] ?? NO_SIDE), ...change } }));
  }, []);
  /** Opens the panel for the conversation used last. */
  const setSide = useCallback(
    (change: Partial<Side>) => {
      setSideOf(currentId);
      changeSide(currentId, change);
    },
    [currentId, changeSide],
  );
  const setPanel = useCallback(
    (panel: SidePanelKind | null) =>
      panel ? setSide({ panel, opened: null }) : changeSide(sideId, { panel, opened: null }),
    [setSide, changeSide, sideId],
  );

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

  useEffect(
    () => configureSpeech(config?.ui.speech_voice ?? "", config?.ui.speech_rate ?? 1),
    [config?.ui.speech_voice, config?.ui.speech_rate],
  );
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
  const sidePages = useMemo(() => pagesOf(beside.messages), [beside.messages]);
  // The buttons of the panel are on the last conversation, whichever has the focus.
  const { messages: lastMessages } = run.view(panes[panes.length - 1] ?? null);
  const hasPage = useMemo(() => pagesOf(lastMessages).length > 0, [lastMessages]);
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
  }, [currentId, pages, running, panel, panes.length, setPanel]);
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

  /** What was typed in a new conversation before the window closed, back in a new one. */
  const resumeDraft = useRef(async (_known: string[]) => {});
  resumeDraft.current = async (known) => {
    const text = adopt(known);
    if (!text) return;
    const id = await newChat();
    if (id) setDrafts((previous) => ({ ...previous, [id]: text }));
  };
  useEffect(() => {
    let cancelled = false;
    load()
      .then(async (list) => {
        if (cancelled) return;
        await start(list);
        if (!cancelled) await resumeDraft.current(list.map((item) => item.id));
      })
      .catch((cause) => !cancelled && setFatal(errorMessage(cause)));
    return () => {
      cancelled = true;
    };
  }, [load, start]);

  // A scheduled task that could not start has no conversation to say it in.
  useEffect(() => {
    const subscription = listen<{ name: string; error: string }>("agion://task", (event) =>
      toast(
        "error",
        `La tâche planifiée « ${event.payload.name} » n'a pas pu démarrer : ${told(event.payload.error)}`,
      ),
    );
    return () => void subscription.then((unlisten) => unlisten());
  }, [toast]);

  const busy = Object.values(run.runs).some((mark) => mark.state === "running");

  /** Gives a conversation the model and the effort of these settings, and to it alone. */
  const keepModel = (id: string, next: Config) =>
    editSessions(api.setSessionModel(id, sessionModel(next)));

  const selectModel = async (id: string, choice: ModelChoice): Promise<boolean> => {
    if (!config) return false;
    if (choice.profile === LOCAL && choice.model !== config.model_path) {
      if (!(await loadLocal({ ...config, model_path: choice.model }, busy))) return false;
    }
    const before = settingsOf(config, run.view(id).session?.choice);
    const kept = await keepModel(id, settingsOf(config, run.view(id).session?.choice, choice));
    if (kept) {
      // The one left first: going back to it is the most likely next pick.
      const left = before.model.provider === "api" ? activeProfile(before) : null;
      if (left) noteModel({ profile: left.id, model: left.model });
      else if (before.model_path) noteModel({ profile: LOCAL, model: before.model_path });
      noteModel(choice);
    }
    return kept;
  };

  /** Has a model summarise the conversation, then goes on with it. */
  const compactTo = async (id: string, choice: ModelChoice) => {
    if (!config) return;
    const ready =
      choice.model === config.model_path &&
      (server?.state === "running" || server?.state === "starting" || server?.unloaded);
    if (choice.profile === LOCAL && !ready) {
      // The model in use stays until the summary is written.
      if (!(await loadLocal({ ...config, model_path: choice.model }, busy))) return;
    }
    const next = settingsOf(config, run.view(id).session?.choice, choice);
    const done = await run.view(id).compact(next.model);
    // Failed: the model stays, or the next message would send the whole conversation to the new one.
    if (!done) return;
    if (!(await keepModel(id, next))) return;
    toast(
      "success",
      done.summarized_messages > 0
        ? `Conversation compactée : environ ${formatNumber(done.before)} tokens ramenés à ${formatNumber(done.after)}. Elle continue avec ${fullLabel(choice)}.`
        : `Conversation déjà courte, gardée telle quelle. Elle continue avec ${fullLabel(choice)}.`,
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
      setSide({ panel: "files", opened: { path, sessionId: id } });
    },
    [openPath, setSide],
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

  const changed = useCallback(() => setRevision((value) => value + 1), [setRevision]);
  const { undo, undoBackup, undoWork, rewind } = useUndo(toast, setConfirmation, changed);

  /** Puts passages of earlier messages above what is being written. */
  const addQuotes = (id: string, more: Quote[] = []) =>
    setQuotes((previous) => ({ ...previous, [id]: withQuotes(previous[id], more) }));

  /** Opens the conversation a passage comes from, at that passage. */
  const openQuote = ({ id, text, session }: Quote) => {
    if (!session) return;
    setArriving(text ? { session: session.id, message: id } : null);
    selectSession(session.id);
  };

  /** Back to before a message, which returns to the composer with its files. */
  const rewindTo = (id: string, message: Message) =>
    rewind(id, message, async (session) => {
      run.rewound(session);
      const files = message.meta?.attachments ?? [];
      setDrafts((previous) => ({
        ...previous,
        [id]: [message.content, previous[id]].filter(Boolean).join("\n"),
      }));
      setPending((previous) => ({ ...previous, [id]: [...files, ...(previous[id] ?? [])] }));
      addQuotes(id, message.meta?.quotes);
      await editSessions();
    });

  /** The same start in a copy, with the message to write again; nothing changes here. */
  const branch = async (id: string, message: Message) => {
    const copy = await duplicate(id, message.id);
    if (!copy) return;
    setDrafts((previous) => ({ ...previous, [copy]: message.content ?? "" }));
    addQuotes(copy, message.meta?.quotes);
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

  const showPage = useCallback(
    (next: string) => setSide({ panel: "page", opened: null, page: next }),
    [setSide],
  );

  const startServer = useCallback(() => {
    api.serverStart().catch((cause) => {
      toast("error", errorMessage(cause));
      setServerOpen(true);
    });
  }, [toast]);

  const runCommand = useCommands({
    config,
    run,
    toast,
    models,
    apiModels,
    settingsOf,
    selectModel,
    keepModel,
    showHelp: () => setHelpOpen(true),
    compare: (id, prompt) => setComparing({ id, prompt }),
    showUsage: (id) => setUsageAt((all) => ({ ...all, [id]: Date.now() })),
  });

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
    setQuotes((previous) => ({ ...previous, [id]: [] }));
    post(id, text, files, quotes[id] ?? []);
  };

  const [resuming, setResuming] = useState<Resumed | null>(null);
  /** Runs `go`, once the user has said how to go on with a heavy conversation of another computer. */
  const resumed = (id: string, go: () => void, giveUp: () => void = () => undefined) => {
    if (run.view(id).running) return go();
    // Without an answer the message goes as usual.
    void api.resumeAdvice(id).then(
      (advice) => (advice ? setResuming({ id, advice, go, giveUp }) : go()),
      () => go(),
    );
  };

  /** Shortens the conversation first when asked to, then goes on. Nothing is sent when that fails. */
  const resumeWith = async (
    { id, go, giveUp }: Resumed,
    choice: "shorten" | "summarise" | "whole",
  ) => {
    setResuming(null);
    if (choice !== "whole") {
      const view = run.view(id);
      const own = config && settingsOf(config, view.session?.choice);
      const done = own && (await view.compact(own.model, undefined, choice === "shorten"));
      if (!done) return giveUp();
      toast(
        "success",
        `Conversation compactée : environ ${formatNumber(done.before)} tokens ramenés à ${formatNumber(done.after)}. Tout l'historique reste lisible.`,
      );
    }
    await api.resumeDecided(id).catch(() => undefined);
    go();
  };

  /** Refused before it was stored: gives the text and files back unless new ones came. */
  const giveBack = (id: string, text: string, files: Attachment[], quoted: Quote[]) => {
    setDrafts((previous) => (previous[id] ? previous : { ...previous, [id]: text }));
    setPending((previous) => (previous[id]?.length ? previous : { ...previous, [id]: files }));
    addQuotes(id, quoted);
  };

  const post = (id: string, text: string, files: Attachment[], quoted: Quote[] = []) =>
    resumed(
      id,
      () => deliver(id, text, files, quoted),
      () => giveBack(id, text, files, quoted),
    );

  const deliver = (id: string, text: string, files: Attachment[], quoted: Quote[]) => {
    const { session, running, send } = run.view(id);
    // The settings ask for an effort its model does not have: what the menu
    // shows is what is sent.
    const own = config && settingsOf(config, session?.choice);
    const asked = session?.choice?.effort ?? config?.agent.reasoning_effort;
    const fits = running || !own || own.agent.reasoning_effort === asked;
    void (fits ? Promise.resolve(true) : keepModel(id, own))
      .then((kept) => kept && send(text, files, quoted))
      .then((sent) => {
        if (!sent) giveBack(id, text, files, quoted);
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
      addQuotes(
        id,
        queued.flatMap((item) => item.quotes),
      );
      run.dropQueued(id);
    }
  });

  /** Takes back a message that waits, to write it again or for good. */
  const withdraw = async (id: string, messageId: string, edit: boolean) => {
    const { queued, withdraw } = run.view(id);
    const message = queued.find((item) => item.id === messageId);
    if (!message) return;
    if (!(await withdraw(messageId))) {
      toast("info", "L'agent a déjà lu ce message.");
      return;
    }
    if (!edit) return;
    setDrafts((previous) => ({
      ...previous,
      [id]: [message.text, previous[id]].filter(Boolean).join("\n"),
    }));
    setPending((previous) => ({
      ...previous,
      [id]: [...message.attachments, ...(previous[id] ?? [])],
    }));
    addQuotes(id, message.quotes);
  };

  const recall = (id: string) => {
    const last = [...run.view(id).messages]
      .reverse()
      .find((message) => message.role === "user" && message.content && !toldByAgion(message));
    if (last?.content) setDrafts((previous) => ({ ...previous, [id]: last.content! }));
  };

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
  const dropping = useFileDrop((paths, over) => {
    if (over) selectSession(over);
    void attach(over ?? currentId, (id) => api.addAttachments(id, paths));
  }, selectSession);

  useShortcuts({
    k: () => setPaletteOpen((value) => !value),
    n: () => void newChat(),
    ",": () => config && setSettingsTab(modelsTab(config)),
    b: () => setSidebarHidden((value) => !value),
    j: () => currentId && toggleTerminal(currentId),
    f: () =>
      currentId &&
      setFinding((previous) => ({
        id: currentId,
        query: previous?.id === currentId ? previous.query : "",
        asked: Date.now(),
      })),
    "/": () => setShortcutsOpen(true),
    "+": () => zoom(1),
    "=": () => zoom(1),
    "-": () => zoom(-1),
    "0": () => zoom(0),
    // The same key without Shift on a French keyboard.
    à: () => zoom(0),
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

  /** The conversation's own folder, else its project's, else the settings'. */
  const workspaceOf = (session: Session | SessionSummary | null) => {
    const project = config.projects.find((item) => item.name === session?.collection);
    return session?.workspace ?? (project?.workspace || config.agent.workspace);
  };
  /** Where a passage can be quoted: a new conversation, or one of the others. */
  const quoteTargets = ({ from, quote }: { from: string; quote: Quote }): PaletteAction[] => {
    const origin = run.view(from).session;
    const put = (id: string) => addQuotes(id, [quote]);
    return [
      {
        id: "new",
        group: "",
        label: "Nouvelle conversation",
        run: () =>
          void newChat(origin?.collection ?? undefined, origin?.chat).then((id) => id && put(id)),
      },
      ...referencesFor(origin, sessions, workspaceOf).map((other) => ({
        id: other.id,
        group: other.near ? "Conversations du projet" : "Autres conversations",
        label: other.title,
        hint: formatMoment(other.updated_at),
        run: () => {
          put(other.id);
          selectSession(other.id);
        },
      })),
    ];
  };
  const resumeAgent = async () => {
    try {
      const found = await api.listAgentSessions();
      setAgentFound(agentActions(found, workspaceOf(session), (item) => void importAgent(item)));
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  };
  const actions = paletteActions({
    config,
    session,
    sessions,
    currentId,
    running,
    hasMessages: run.messages.length > 0,
    terminal: currentId !== null && terminals.includes(currentId),
    sidebarHidden,
    newChat: (free) => void newChat(undefined, free || undefined),
    resumeAgent: () => void resumeAgent(),
    compare: () => setComparing({ id: currentId, prompt: (drafts[currentId ?? ""] ?? "").trim() }),
    applyConfig,
    duplicate: () => currentId && void duplicate(currentId),
    toggleWorktree: () => currentId && toggleWorktree(currentId, session?.worktree),
    undo: () => void undo(),
    openWorkspace: () => void openPath(workspaceOf(session), currentId),
    toggleTerminal: () => currentId && toggleTerminal(currentId),
    toggleSidebar: () => setSidebarHidden((value) => !value),
    showShortcuts: () => setShortcutsOpen(true),
    setPanel,
    setSettingsTab,
    openServer: () => setServerOpen(true),
    selectSession: (id) => void selectSession(id),
  });

  /** One conversation on screen: its bar, its messages, where to write. */
  const { runs, live } = run;
  const viewOf = run.view;
  const pane = (id: string | null, index: number) => {
    const run = viewOf(id);
    const { session, running } = run;
    const own = settingsOf(config, session?.choice);
    const { blocked, notice: problem } = readiness(
      own,
      { config, server, appInfo },
      {
        openModels: () => setSettingsTab("models"),
        loadModel: (path) => void loadLocal({ ...config, model_path: path }, busy),
        openServer: () => setServerOpen(true),
        startServer,
      },
    );
    const claude =
      own.model.provider === "api" && agentOf(own, own.model.active_profile) === "claude-code";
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
    const asked = id ? (usageAt[id] ?? null) : null;
    const empty = run.messages.length === 0 && !running && !run.error && asked === null;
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
          title={session ? told(session.title) : "Agion"}
          renameDisabled={running}
          onRename={(title) => id && void editSessions(api.renameSession(id, title))}
          onToggleSidebar={index === 0 ? () => setSidebarHidden((value) => !value) : undefined}
          panel={panel}
          onPanel={index === panes.length - 1 || !id ? setPanel : undefined}
          hasPage={index === panes.length - 1 && hasPage}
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
              since={Math.max(lastRead(run.messages), session?.warmed_at ?? 0)}
              running={running}
              tokens={run.context?.tokens ?? session?.claude?.tokens ?? null}
              budget={run.context?.budget ?? null}
            />
          )}
        </Topbar>

        <MediaSession.Provider value={id}>
          <Thread
            onVoiceNeed={askVoice}
            sessionId={id}
            messages={run.messages}
            live={live}
            agents={run.agents}
            running={running}
            waiting={Boolean(run.approval)}
            activity={run.activity}
            calling={run.calling}
            titleOf={(other) => sessions.find((session) => session.id === other)?.title}
            onOpenSession={(other) => void selectSession(other)}
            error={run.error}
            revision={revision}
            find={finding && finding.id === id ? finding : null}
            onFind={(query) => {
              setFinding((previous) =>
                query === null || !previous ? null : { ...previous, query },
              );
              if (query === null) document.querySelector("textarea")?.focus();
            }}
            onOpenPath={openPathIn[id ?? ""]}
            onShowPage={showPage}
            onUndo={undoWork}
            onRewind={id ? (message) => void rewindTo(id, message) : undefined}
            onBranch={id ? (message) => void branch(id, message) : undefined}
            onQuote={id && (!empty || running) ? (quote) => addQuotes(id, [quote]) : undefined}
            onQuoteElsewhere={
              id && !empty
                ? (quote) => {
                    const title = session?.title ?? "";
                    setQuoting({ from: id, quote: { ...quote, session: { id, title } } });
                  }
                : undefined
            }
            onOpenQuote={openQuote}
            arriving={arriving}
            onArrived={() => setArriving(null)}
            onRegenerate={() => id && resumed(id, run.regenerate)}
            onDismissError={run.dismissError}
            empty={<EmptyState chat={session?.chat} />}
            note={
              asked !== null && id
                ? {
                    at: asked,
                    content: (
                      <UsageCard
                        key={asked}
                        sessionId={id}
                        usage={session?.usage}
                        turns={run.messages.filter((message) => message.role === "user").length}
                        context={run.context}
                        profile={own.model.provider === "api" ? activeProfile(own) : undefined}
                        revision={`${run.messages.length} ${session?.updated_at} ${running}`}
                        onClose={() => setUsageAt((all) => ({ ...all, [id]: null }))}
                      />
                    ),
                  }
                : null
            }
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
          onShowComparison={
            session?.comparison ? () => setComparison(session.comparison!.id) : undefined
          }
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
          keepWarm={session?.keep_warm ?? false}
          onKeepWarm={
            session ? (on) => void editSessions(api.setSessionKeepWarm(session.id, on)) : undefined
          }
          onOpenSettings={setSettingsTab}
          context={run.messages.length > 0 ? run.context : null}
          elsewhere={blockingRun(runs, sessions, id, config, session?.choice)}
          queued={run.queued.map((item) => ({ id: item.id, text: item.text || "Pièces jointes" }))}
          onWithdraw={(message, edit) => id && void withdraw(id, message, edit)}
          onRecall={id && run.messages.length > 0 ? () => recall(id) : undefined}
          onError={(message) => toast("error", message)}
          onVoiceNeed={askVoice}
          onOpenSession={selectSession}
          onOpenPath={(path) => void openPath(path, id)}
          attachments={id ? (pending[id] ?? []) : []}
          quotes={id ? quotes[id] : undefined}
          onRemoveQuote={(gone) =>
            id &&
            setQuotes((previous) => ({
              ...previous,
              [id]: (previous[id] ?? []).filter((quote) => quote !== gone),
            }))
          }
          references={referencesFor(session, sessions, workspaceOf)}
          onQuote={(quote) => id && addQuotes(id, [quote])}
          onOpenQuote={openQuote}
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
            {config.model.profiles.some((profile) => programOf(profile.base_url)) && (
              <div className="starters">
                <ul>
                  <li>
                    <button type="button" onClick={() => void resumeAgent()}>
                      {RESUME_AGENT}
                    </button>
                  </li>
                </ul>
              </div>
            )}
            <Home sessions={sessions} runs={runs} currentId={id} onOpen={selectSession} />
          </div>
        )}
        {id && terminals.includes(id) && (
          <Suspense fallback={null}>
            <TerminalPanel
              key={id}
              sessionId={id}
              folder={session?.chat ? "Ton dossier personnel" : workspaceOf(session)}
              onHide={() => hideTerminal(id)}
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
      <PassageBanner sessions={sessions} onError={(message) => toast("error", message)} />
      <Sidebar
        sessions={sessions}
        currentId={currentId}
        splits={splits}
        dropOn={dropping && !panes.includes(dropping) ? dropping : null}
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
        onSelect={(id, words) => {
          setFinding(words ? { id, query: words, asked: 0 } : null);
          selectSession(id);
        }}
        onDelete={(targets) => {
          targets.forEach((target) => deletedDrafts.current.add(target.id));
          void deleteSessions(targets.map((target) => target.id));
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
          pages={sidePages}
          page={page && sidePages.includes(page) ? page : sidePages[0]}
          onPage={(page) => changeSide(sideId, { page })}
          sessionId={sideId}
          changes={`${changesIn(beside.messages)} ${revision}`}
          running={beside.running}
          onClose={() => setPanel(null)}
        />
      )}
      {panel && panel !== "page" && (
        <MediaSession.Provider value={sideId}>
          <SidePanel
            kind={panel}
            opened={opened}
            messages={beside.messages}
            stats={stats}
            revision={revision}
            sessionId={sideId}
            workspace={beside.session?.workspace ?? null}
            onClose={() => setPanel(null)}
            onOpenPath={(path) => void openPath(path, sideId)}
            onUndo={() => void undo()}
            onAnnotate={(text) => sideId && post(sideId, text, [])}
            onUndoBackup={undoBackup}
          />
        </MediaSession.Provider>
      )}

      {settingsTab && (
        <SettingsDialog
          config={config}
          initialTab={settingsTab}
          initialSetting={setting}
          models={models}
          apiModels={apiModels}
          appInfo={appInfo}
          onClose={(saved) => {
            setSettingsTab(null);
            if (saved) toast("success", "Réglages enregistrés.");
            // Deleting a plugin changes the settings at once, saved or not.
            void reloadConfig().catch(() => undefined);
          }}
          onSave={saveSettings}
          onRefreshModels={async (everywhere) => setModels(await api.listModels(everywhere))}
          onOpenServer={() => {
            setSettingsTab(null);
            setServerOpen(true);
          }}
          onRestartServer={api.serverRestart}
          sessions={sessions}
          currentId={currentId}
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
            onDismiss={() => setOnboardingSkipped(true)}
            onUseApi={() => {
              setOnboardingSkipped(true);
              setSettingsTab("models");
            }}
            onUseProfile={async (profile, workspace) => {
              setConfig(
                await api.saveConfig({
                  ...config,
                  agent: { ...config.agent, workspace },
                  model: {
                    ...config.model,
                    provider: "api",
                    active_profile: profile.id,
                    profiles: [...config.model.profiles, profile],
                  },
                }),
              );
              setAppInfo(await api.getAppInfo());
            }}
            onUseFile={async (modelPath, workspace) => {
              const imported = await api.importModel(modelPath);
              setConfig(
                await api.saveConfig({ ...imported, agent: { ...imported.agent, workspace } }),
              );
              setAppInfo(await api.getAppInfo());
              await api.serverStart();
            }}
          />
        )}

      {resuming && (
        <ResumeChoice
          advice={resuming.advice}
          onChoose={(choice) => void resumeWith(resuming, choice)}
          onClose={() => {
            setResuming(null);
            resuming.giveUp();
          }}
        />
      )}
      {paletteOpen && <CommandPalette actions={actions} onClose={() => setPaletteOpen(false)} />}
      {quoting && (
        <CommandPalette
          label="Citer dans une autre conversation"
          placeholder="Chercher une conversation"
          actions={quoteTargets(quoting)}
          onClose={() => setQuoting(null)}
        />
      )}
      {agentFound && (
        <CommandPalette
          label="Sessions des autres agents"
          placeholder="Chercher une session"
          actions={agentFound}
          onClose={() => setAgentFound(null)}
        />
      )}
      {comparing && (
        <CompareForm
          sessionId={comparing.id}
          initialPrompt={comparing.prompt}
          config={settingsOf(config, run.view(comparing.id).session?.choice)}
          apiModels={apiModels}
          localModels={models}
          onStarted={(id, errors) => {
            setComparing(null);
            setComparison(id);
            for (const error of errors) toast("error", error);
          }}
          onClose={() => setComparing(null)}
        />
      )}
      {comparison && (
        <ComparisonDialog
          id={comparison}
          profiles={config?.model.profiles ?? []}
          runs={run.runs}
          onOpenSession={(id) => {
            setComparison(null);
            void selectSession(id);
          }}
          onOpenPath={(path, id) => {
            setComparison(null);
            void selectSession(id);
            void openPath(path, id);
          }}
          onEnd={(shown, keep) =>
            setConfirmation({
              title: !keep
                ? "Supprimer la comparaison ?"
                : shown.copies
                  ? "Garder ces changements ?"
                  : "Garder cette réponse ?",
              body: !keep
                ? "Toutes ses conversations sont supprimées, avec les changements faits dans leurs copies."
                : shown.copies
                  ? "Les changements arrivent dans le dossier du projet, sans commit. Les autres conversations et leurs copies sont supprimées."
                  : "Sa conversation reste dans la liste. Les autres sont supprimées.",
              confirmLabel: !keep
                ? "Supprimer la comparaison"
                : shown.copies
                  ? "Garder ces changements"
                  : "Garder cette réponse",
              danger: !keep,
              onConfirm: () =>
                void endComparison(
                  comparison,
                  shown.entries.map((entry) => entry.session_id),
                  keep,
                ).then((done) => {
                  if (!done) return;
                  setComparison(null);
                  if (keep) void selectSession(keep);
                }),
            })
          }
          onClose={() => setComparison(null)}
        />
      )}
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

      {shortcutsOpen && <ShortcutsDialog onClose={() => setShortcutsOpen(false)} />}

      <Lightbox />
      <PictureMenu toast={toast} />
      <QuitDialog onError={(cause) => toast("error", errorMessage(cause))} />
      <ToastStack toasts={toasts} onDismiss={dismissToast} onAct={act} onHold={hold} />
    </div>
  );
}
