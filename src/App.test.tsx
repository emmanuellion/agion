// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AppInfo, BackupInfo, Config, Quote, ServerStatus, Session } from "./lib/types";
import { testConfig } from "./lib/testConfig";
import App from "./App";

// The whole interface over a fake backend: its commands are answered by name,
// and its events are sent by hand.
type Answer = (args: Record<string, unknown>) => unknown;
let backend: Record<string, Answer> = {};
let calls: [string, Record<string, unknown>][] = [];
const listeners: Record<string, (event: { payload: unknown }) => void> = {};

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (name: string, args: Record<string, unknown> = {}) => {
    calls.push([name, args]);
    if (!backend[name]) throw `commande inattendue : ${name}`;
    return backend[name](args);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, callback: (event: { payload: unknown }) => void) => {
    listeners[name] = callback;
    return () => {};
  }),
}));
vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: async () => false,
  requestPermission: async () => "denied",
  onAction: async () => ({ unregister: async () => {} }),
}));
// Drawn each time the app itself is.
const drawn = vi.hoisted(() => ({ count: 0 }));
vi.mock("./components/layout/Topbar", async (original) => {
  const real = await original<typeof import("./components/layout/Topbar")>();
  return {
    ...real,
    Topbar: (props: Parameters<typeof real.Topbar>[0]) => {
      drawn.count += 1;
      return <real.Topbar {...props} />;
    },
  };
});
// The shell itself needs a real screen.
vi.mock("./lib/terminals", () => ({
  showTerminal: () => ({
    term: { focus: () => {} },
    fit: { fit: () => {} },
    box: document.createElement("div"),
  }),
  endTerminal: vi.fn(),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn(), revealItemInDir: vi.fn() }));

const SERVER: ServerStatus = {
  state: "running",
  port: 18080,
  model: "petit.gguf",
  pid: 1,
  error: null,
  started_at: 0,
  ctx: 8192,
  binary: null,
  log_path: null,
};
const CONFIG: Config = {
  ...testConfig,
  model_path: "/m/petit.gguf",
  ui: {
    ...testConfig.ui,
    starters: [{ label: "Ranger mes fichiers", text: "Liste mes fichiers." }],
  },
};
const SESSION: Session = {
  id: "a",
  title: "Site perso",
  created_at: 0,
  updated_at: 0,
  messages: [],
  usage: { prompt_tokens: 0, completion_tokens: 0, total_tokens: 0, cached_tokens: 0 },
};

beforeEach(() => {
  calls = [];
  backend = {
    get_config: () => CONFIG,
    ui_seen: () => undefined,
    running_sessions: () => [],
    get_app_info: () =>
      ({
        model: { path: "/m/petit.gguf", exists: true, size: 1, name: "petit", error: null },
      }) as AppInfo,
    server_status: () => SERVER,
    list_models: () => [],
    list_sessions: () => [
      { id: "a", title: "Site perso", created_at: 0, updated_at: 0, message_count: 0, preview: "" },
    ],
    get_session: () => SESSION,
  };
  // jsdom has neither of them.
  vi.stubGlobal("matchMedia", () => ({
    matches: false,
    addEventListener: () => {},
    removeEventListener: () => {},
  }));
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

/** The app once its conversation is on screen. */
async function opened() {
  render(<App />);
  return (await screen.findByLabelText("Message")) as HTMLTextAreaElement;
}

function write(field: HTMLTextAreaElement, text: string) {
  fireEvent.change(field, { target: { value: text } });
  fireEvent.keyDown(field, { key: "Enter" });
}

/** An event of the backend, as the interface hears it. */
function emit(name: string, payload: unknown) {
  act(() => listeners[name]({ payload }));
}

const called = (name: string) => calls.filter(([command]) => command === name);

test("the app opens on the latest conversation, with the suggestions of the settings", async () => {
  const field = await opened();
  expect(called("get_session")[0][1]).toEqual({ id: "a" });
  expect(screen.getAllByText("Site perso").length).toBeGreaterThan(0);

  // An empty conversation offers the suggestions; picking one only fills the composer.
  fireEvent.click(screen.getByRole("button", { name: "Ranger mes fichiers" }));
  expect(field.value).toBe("Liste mes fichiers.");
  expect(called("send_message")).toHaveLength(0);
});

test("quitting while sessions work asks first, and can wait for their end", async () => {
  backend.answer_quit = () => undefined;
  await opened();
  emit("agion://quit", 2);
  const dialog = screen.getByRole("dialog", {
    name: "2 sessions travaillent encore. Quitter quand même ?",
  });
  fireEvent.click(within(dialog).getByRole("button", { name: "Quitter quand elles ont fini" }));
  expect(called("answer_quit").at(-1)?.[1]).toEqual({ answer: "when_done" });
  expect(screen.queryByRole("dialog")).toBeNull();

  // The wait stays on screen, and can be given up.
  fireEvent.click(screen.getByRole("button", { name: "Rester ouvert" }));
  expect(called("answer_quit").at(-1)?.[1]).toEqual({ answer: "cancel" });
  expect(screen.queryByText("Agion quittera quand tout sera fini.")).toBeNull();

  emit("agion://quit", 1);
  fireEvent.keyDown(window, { key: "Escape" });
  expect(called("answer_quit").at(-1)?.[1]).toEqual({ answer: "cancel" });
  emit("agion://quit", 1);
  fireEvent.click(screen.getByRole("button", { name: "Quitter" }));
  expect(called("answer_quit").at(-1)?.[1]).toEqual({ answer: "now" });
});

test("a start that fails says why instead of loading for ever", async () => {
  backend.get_config = () => {
    throw "réglages illisibles";
  };
  render(<App />);
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("Agion n'a pas pu démarrer.");
  expect(alert.textContent).toContain("réglages illisibles");
});

test("a message the backend refuses comes back in the composer", async () => {
  backend.send_message = () => {
    throw "Quatre conversations génèrent déjà.";
  };
  const field = await opened();
  write(field, "Bonjour");
  expect(await screen.findByText("Quatre conversations génèrent déjà.")).toBeTruthy();
  expect(called("send_message")[0][1]).toEqual({
    sessionId: "a",
    content: "Bonjour",
    quotes: [],
    attachments: [],
  });
  await waitFor(() => expect(field.value).toBe("Bonjour"));
});

test("a message written during a run waits, then goes back to the composer if the run never read it", async () => {
  let sent = 0;
  // The first message starts the run, the next ones wait for it.
  backend.send_message = () => (sent++ > 0 ? "m2" : null);
  const field = await opened();
  write(field, "Range le dossier");
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  emit("agion://agent", {
    type: "run_started",
    session_id: "a",
    messages: [{ id: "m1", role: "user", content: "Range le dossier", created_at: 0 }],
  });
  expect(field.value).toBe("");

  write(field, "Et garde les photos");
  const waiting = await screen.findByRole("list", { name: "Messages en attente" });
  expect(within(waiting).getByText("Et garde les photos")).toBeTruthy();
  expect(field.value).toBe("");

  // Stopped before its next step: nothing is lost, the text is back where it was typed.
  emit("agion://agent", {
    type: "error",
    session_id: "a",
    message: "Génération annulée.",
    cancelled: true,
  });
  await waitFor(() => expect(field.value).toBe("Et garde les photos"));
  expect(screen.queryByRole("list", { name: "Messages en attente" })).toBeNull();
});

test("an answer being written draws itself again, and nothing else of the app", async () => {
  render(<App />);
  await screen.findByText("Ranger mes fichiers");
  emit("agion://agent", { type: "run_started", session_id: "a", messages: [] });
  const say = async (text: string) => {
    emit("agion://agent", { type: "delta", session_id: "a", kind: "content", text });
    await screen.findByText((shown) => shown.endsWith(text.trim()));
  };
  await say("Voici");
  const before = drawn.count;
  await say(" la");
  await say(" suite");
  expect(drawn.count).toBe(before);
});

test("a waiting message leaves the list once the run takes it", async () => {
  let sent = 0;
  backend.send_message = () => (sent++ > 0 ? "m2" : null);
  const field = await opened();
  write(field, "Range le dossier");
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  emit("agion://agent", { type: "run_started", session_id: "a", messages: [] });
  write(field, "Et garde les photos");
  await screen.findByRole("list", { name: "Messages en attente" });

  emit("agion://agent", {
    type: "message",
    session_id: "a",
    message: { id: "m2", role: "user", content: "Et garde les photos", created_at: 0 },
  });
  expect(screen.queryByRole("list", { name: "Messages en attente" })).toBeNull();
  // In the thread now, and not given back to the composer.
  expect(screen.getByText("Et garde les photos")).toBeTruthy();
  expect(field.value).toBe("");
});

test("undoing an operation that later ones touched asks first", async () => {
  const entry = (id: string, label: string, later: string[]): BackupInfo => ({
    id,
    label,
    created_at: 0,
    restored: false,
    session: "a",
    command: false,
    undoable: true,
    paths: ["/ws/notes.txt"],
    later,
  });
  backend.list_backups = () => [
    entry("b2", "modifier notes.txt", []),
    entry("b1", "écrire notes.txt", ["modifier notes.txt"]),
  ];
  backend.undo_backup = () => "Dernière modification annulée : écrire notes.txt";
  await opened();
  fireEvent.click(screen.getByRole("button", { name: "Historique des modifications de fichiers" }));

  fireEvent.click(await screen.findByRole("button", { name: "Annuler « écrire notes.txt »" }));
  const dialog = await screen.findByRole("dialog");
  expect(dialog.textContent).toContain("modifier notes.txt");
  expect(called("undo_backup")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "Annuler quand même" }));
  await waitFor(() => expect(called("undo_backup")).toEqual([["undo_backup", { id: "b1" }]]));
  expect(await screen.findByText("Dernière modification annulée : écrire notes.txt")).toBeTruthy();

  // Nothing came after this one: no question.
  fireEvent.click(screen.getByRole("button", { name: "Annuler « modifier notes.txt »" }));
  await waitFor(() => expect(called("undo_backup")).toHaveLength(2));
  expect(called("undo_backup")[1][1]).toEqual({ id: "b2" });
});

/** A conversation where the agent wrote a page. */
function withPage(): Session {
  return {
    ...SESSION,
    messages: [
      { id: "u1", role: "user", content: "Fais une page", created_at: 10 },
      {
        id: "t1",
        role: "tool",
        content: JSON.stringify({ ok: true, result: { path: "site/index.html", created: true } }),
        created_at: 20,
        meta: { tool: "write_file", risk: "write", summary: "Écrire la page" },
      },
      { id: "r1", role: "assistant", content: "La page est prête.", created_at: 30 },
    ],
  };
}

test("a finished request shows its files, and undoes them once confirmed", async () => {
  const entry = (id: string, created_at: number, restored: boolean): BackupInfo => ({
    id,
    label: "écriture de fichier",
    created_at,
    restored,
    session: "a",
    command: false,
    undoable: true,
    paths: [`/ws/${id}`],
    later: [],
  });
  let undone = false;
  backend.get_session = withPage;
  backend.list_backups = () => [entry("b2", 16, undone), entry("b1", 15, undone)];
  backend.undo_backup = () => ((undone = true), "ok");
  await opened();
  const card = await screen.findByRole("region", { name: "Résultat du travail" });
  expect(within(card).getByRole("heading").textContent).toBe("1 fichier créé");
  fireEvent.click(await within(card).findByRole("button", { name: "Annuler ces modifications" }));
  const dialog = await screen.findByRole("dialog");
  expect(called("undo_backup")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "Annuler les modifications" }));
  // The latest first: the oldest state is the one that stays.
  await waitFor(() =>
    expect(called("undo_backup").map(([, args]) => args.id)).toEqual(["b2", "b1"]),
  );
  expect(await within(card).findByText("Modifications annulées")).toBeTruthy();
});

test("the page of a conversation shows beside it, or says why it cannot", async () => {
  backend.get_session = withPage;
  backend.live_page = () => "http://127.0.0.1:5000/site/index.html";
  await opened();
  fireEvent.click(await screen.findByRole("button", { name: "Voir la page" }));
  const frame = await screen.findByTitle("Aperçu de site/index.html");
  expect(frame.getAttribute("src")).toBe("http://127.0.0.1:5000/site/index.html");
  // It may run its scripts, never take the place of Agion.
  expect(frame.getAttribute("sandbox")).toBe("allow-scripts allow-same-origin allow-forms");
  expect(called("live_page")[0][1]).toEqual({ page: "site/index.html", sessionId: "a" });

  backend.live_page = () => {
    throw "cette page n'existe plus";
  };
  fireEvent.click(screen.getByRole("button", { name: "Recharger la page" }));
  expect((await screen.findByRole("alert")).textContent).toBe("cette page n'existe plus");
});

test("an empty conversation offers the latest ones, and what waits for the user first", async () => {
  const item = (id: string, title: string, updated_at: number) => ({
    id,
    title,
    created_at: 0,
    updated_at,
    message_count: 2,
    preview: "",
    result: `Résultat de ${title}`,
  });
  backend.list_sessions = () => [
    { id: "a", title: "Vide", created_at: 0, updated_at: 9, message_count: 0, preview: "" },
    item("b", "Budget", 1),
    item("c", "Voyage", 2),
    item("d", "Site", 3),
  ];
  await opened();
  const recent = await screen.findByRole("region", { name: "Reprendre" });
  const titles = () =>
    within(recent)
      .getAllByRole("button")
      .map((button) => button.querySelector(".tile__title")?.textContent);
  expect(titles()).toEqual(["Site", "Voyage", "Budget"]);
  expect(within(recent).getByText("Résultat de Site")).toBeTruthy();

  emit("agion://agent", { type: "run_started", session_id: "c" });
  const active = await screen.findByRole("region", { name: "En ce moment" });
  expect(within(active).getByRole("button").textContent).toContain("VoyageEn cours");
  // Listed once.
  expect(titles()).toEqual(["Site", "Budget"]);
});

test("a scheduled task that could not start is said in a toast", async () => {
  await opened();
  emit("agion://task", { name: "Veille du matin", error: "Le serveur local est arrêté." });
  expect(
    screen.getByText(
      "La tâche planifiée « Veille du matin » n'a pas pu démarrer : Le serveur local est arrêté.",
    ),
  ).toBeTruthy();
});

test("a new version is installed only once confirmed", async () => {
  backend.update_ready = () => null;
  backend.install_update = () => {
    throw "Une réponse est en cours.";
  };
  await opened();
  expect(screen.queryByRole("button", { name: /Installer Agion/ })).toBeNull();
  emit("agion://update", "0.3.0");
  fireEvent.click(screen.getByRole("button", { name: "Installer Agion 0.3.0" }));
  const dialog = await screen.findByRole("dialog");
  expect(called("install_update")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "Installer et redémarrer" }));
  expect(await screen.findByText("Une réponse est en cours.")).toBeTruthy();
});

test("Toujours autoriser saves the rule before it lets the call go", async () => {
  backend.save_config = (args) => (args as { config: Config }).config;
  backend.resolve_approval = () => null;
  await opened();
  const always = { tool: "write_file", target: "", folder: "", label: "le tool « Écrire »" };
  emit("agion://agent", {
    type: "approval_request",
    session_id: "a",
    call_id: "c1",
    name: "write_file",
    args: { path: "a.txt", content: "x" },
    risk: "write",
    summary: "Écrire « a.txt »",
    reason: "",
    always,
  });
  fireEvent.click(screen.getByRole("button", { name: "Toujours autoriser" }));
  await waitFor(() => expect(called("resolve_approval")).toHaveLength(1));
  const order = calls.map(([name]) => name).filter((name) => /save_config|resolve/.test(name));
  expect(order).toEqual(["save_config", "resolve_approval"]);
  const saved = called("save_config")[0][1] as { config: Config };
  expect(saved.config.agent.always_allow).toEqual([always]);
  expect(called("resolve_approval")[0][1]).toMatchObject({ callId: "c1", allow: true });
});

test("requests of several sub-agents are answered one after the other", async () => {
  backend.resolve_approval = () => null;
  await opened();
  const ask = (call_id: string, summary: string) =>
    emit("agion://agent", {
      type: "approval_request",
      session_id: "a",
      call_id,
      name: "write_file",
      args: { path: "a.txt", content: "x" },
      risk: "write",
      summary,
      reason: "",
    });
  ask("c1", "Écrire « un »");
  ask("c2", "Écrire « deux »");
  ask("c3", "Écrire « trois »");
  expect(screen.getByRole("heading", { name: "Écrire « un »" })).toBeTruthy();
  // The second expires before its turn.
  emit("agion://agent", {
    type: "approval_resolved",
    session_id: "a",
    call_id: "c2",
    allowed: false,
  });
  fireEvent.click(screen.getByRole("button", { name: "Autoriser" }));
  expect(await screen.findByRole("heading", { name: "Écrire « trois »" })).toBeTruthy();
  expect(called("resolve_approval")[0][1]).toMatchObject({ callId: "c1", allow: true });
});

test("Compact lists every connection, and switches only once the summary is written", async () => {
  const profile = (id: string, name: string, model: string) => ({
    id,
    name,
    base_url: `https://${id}.test/v1`,
    api_key: "",
    model,
    context_window: 100_000,
    keep_reasoning: false,
    drop_reasoning: false,
    text_only: false,
    max_steps: 0,
    max_tokens: 0,
    headers: {},
    messages_api: false,
    models: null,
    config_dir: "",
  });
  const model: Config["model"] = {
    provider: "api",
    active_profile: "un",
    profiles: [
      profile("un", "Service un", "grand"),
      profile("deux", "Service deux", "leger"),
      { ...profile("trois", "Claude Code", "opus"), base_url: "claude-code:" },
    ],
  };
  const message = { id: "m1", role: "user", content: "Range le dossier", created_at: 0 };
  backend.get_config = () => ({ ...CONFIG, model });
  backend.get_session = () => ({ ...SESSION, messages: [message] });
  backend.save_config = (args) => (args as { config: Config }).config;
  backend.set_session_model = (args) => ({ ...SESSION, choice: args.choice });
  backend.compact_session = () => {
    throw "Insufficient Balance";
  };
  await opened();
  const pick = () => {
    fireEvent.click(screen.getByRole("button", { name: "Compact" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "leger" }));
  };
  fireEvent.click(screen.getByRole("button", { name: "Compact" }));
  expect(screen.getByRole("menuitem", { name: /grand.*Actuel/ })).toBeTruthy();
  expect(screen.getByRole("menuitem", { name: "opus" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Compact" }));

  // Refused: the conversation keeps its model, or the next message would send everything to the other.
  pick();
  expect(await screen.findByText("Insufficient Balance")).toBeTruthy();
  expect(called("set_session_model")).toHaveLength(0);
  expect(called("save_config")).toHaveLength(0);

  backend.compact_session = () => ({ summarized_messages: 40, before: 90_000, after: 7_000 });
  pick();
  expect(await screen.findByText(/Elle continue avec leger/)).toBeTruthy();
  expect(called("compact_session")[1][1]).toMatchObject({
    sessionId: "a",
    model: { provider: "api", active_profile: "deux" },
  });
  // The conversation takes the new model; the settings keep theirs.
  expect(called("set_session_model")[0][1]).toMatchObject({
    id: "a",
    choice: { profile: "deux", model: "leger" },
  });
  expect(called("save_config")).toHaveLength(0);
});

test("compacting to another local file loads it first, without switching before the summary", async () => {
  const model = { path: "/m/grand.gguf", name: "grand.gguf", size: 1, source: "" };
  const message = { id: "m1", role: "user", content: "Range le dossier", created_at: 0 };
  let config = { ...CONFIG, model: { ...CONFIG.model, provider: "api" } } as Config;
  backend.get_config = () => config;
  backend.list_models = () => [model];
  backend.get_session = () => ({ ...SESSION, messages: [message] });
  backend.save_config = (args) => (config = (args as { config: Config }).config);
  backend.set_session_model = (args) => ({ ...SESSION, choice: args.choice });
  backend.server_restart = () => ({ ...SERVER, state: "starting" });
  backend.compact_session = () => ({ summarized_messages: 0, before: 10, after: 10 });
  await opened();
  fireEvent.click(screen.getByRole("button", { name: "Compact" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "grand" }));
  expect(await screen.findByText(/Elle continue avec grand/)).toBeTruthy();
  const order = calls
    .map(([name]) => name)
    .filter((name) => /save_config|restart|compact|set_session_model/.test(name));
  expect(order).toEqual(["save_config", "server_restart", "compact_session", "set_session_model"]);
  const saves = called("save_config").map(([, args]) => (args as { config: Config }).config);
  expect(saves.map((item) => [item.model_path, item.model.provider])).toEqual([
    ["/m/grand.gguf", "api"],
  ]);
  expect(called("set_session_model")[0][1]).toMatchObject({
    id: "a",
    choice: { profile: "local", model: "/m/grand.gguf" },
  });
});

/** Three conversations in the list, each with its own first message. */
function someConversations() {
  const session = (id: string, title: string): Session => ({
    ...SESSION,
    id,
    title,
    messages: [{ id: `m-${id}`, role: "user", content: `Bonjour ${title}`, created_at: 0 }],
  });
  const all = [session("a", "Site perso"), session("b", "Budget"), session("c", "Voyage")];
  backend.list_sessions = () => all.map((item) => ({ ...item, message_count: 1, preview: "" }));
  backend.get_session = ({ id }) => all.find((item) => item.id === id);
  backend.send_message = () => false;
}

/** jsdom has no layout: the panes are given one, 1000 px wide in all from x = 300. */
function dragTo(title: string, x: number) {
  const zone = document.querySelector<HTMLElement>(".panes")!;
  zone.getBoundingClientRect = () => new DOMRect(300, 0, 1000, 800);
  const panes = screen.getAllByRole("main");
  const width = 1000 / panes.length;
  panes.forEach((pane, index) => {
    pane.getBoundingClientRect = () => new DOMRect(300 + index * width, 0, width, 800);
  });
  const row = screen.getByRole("navigation").querySelector(`[title^="${title}"]`)!;
  const at = (type: string, clientX: number) =>
    new MouseEvent(type, { bubbles: true, clientX, clientY: 100, button: 0 });
  act(() => void row.dispatchEvent(at("pointerdown", 20)));
  act(() => void window.dispatchEvent(at("pointermove", x)));
  return () => act(() => void window.dispatchEvent(at("pointerup", x)));
}

test("a conversation dropped on the right opens beside, answers on its own, then separates", async () => {
  localStorage.clear();
  someConversations();
  await opened();
  const drop = dragTo("Budget", 1200);
  expect(screen.getByText("Ouvrir ici")).toBeTruthy();
  drop();

  await screen.findByText("Bonjour Budget");
  expect(screen.getByText("Bonjour Site perso")).toBeTruthy();
  expect(screen.getByRole("group", { name: "Côte à côte : Site perso et Budget" })).toBeTruthy();

  // Each side writes to its own conversation, and only shows its own run.
  const [left, right] = screen.getAllByLabelText("Message") as HTMLTextAreaElement[];
  write(right, "Fais le total");
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  expect(called("send_message")[0][1]).toMatchObject({ sessionId: "b", content: "Fais le total" });
  // A local model answers one conversation at a time: the other side waits for its turn.
  emit("agion://agent", { type: "run_finished", session_id: "b" });
  write(left, "Range le dossier");
  await waitFor(() => expect(called("send_message")).toHaveLength(2));
  expect(called("send_message")[1][1]).toMatchObject({ sessionId: "a" });
  emit("agion://agent", { type: "activity", session_id: "a", text: "Lit index.html" });
  const [first, second] = screen.getAllByRole("main");
  expect(within(first).getByText("Lit index.html")).toBeTruthy();
  expect(within(second).queryByText("Lit index.html")).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Séparer et fermer « Site perso »" }));
  await waitFor(() => expect(screen.getAllByRole("main")).toHaveLength(1));
  expect(screen.getByText("Bonjour Budget")).toBeTruthy();
  expect(screen.queryByRole("group", { name: /Côte à côte/ })).toBeNull();
});

test("a third conversation opens between two, and closing one leaves the others", async () => {
  localStorage.setItem("agion-splits", JSON.stringify([["a", "b"]]));
  someConversations();
  await opened();
  await screen.findByText("Bonjour Budget");
  const shown = () => screen.getAllByRole("main").map((pane) => pane.dataset.session);
  dragTo("Voyage", 800)();
  await screen.findByText("Bonjour Voyage");
  expect(shown()).toEqual(["a", "c", "b"]);
  expect(
    screen.getByRole("group", { name: "Côte à côte : Site perso, Voyage et Budget" }),
  ).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Séparer et fermer « Voyage »" }));
  await waitFor(() => expect(shown()).toEqual(["a", "b"]));
  expect(JSON.parse(localStorage.getItem("agion-splits")!)).toEqual([["a", "b"]]);
  localStorage.clear();
});

test("the edge between two conversations changes their widths, which are kept", async () => {
  localStorage.setItem("agion-splits", JSON.stringify([["a", "b"]]));
  someConversations();
  await opened();
  await screen.findByText("Bonjour Budget");
  const flex = () => screen.getAllByRole("main").map((pane) => pane.style.flex);
  const edge = screen.getByRole("separator");
  vi.spyOn(document.querySelector(".panes")!, "clientWidth", "get").mockReturnValue(1001);
  for (const pane of screen.getAllByRole("main"))
    pane.getBoundingClientRect = () => new DOMRect(0, 0, 500, 800);
  fireEvent.keyDown(edge, { key: "ArrowRight" });
  expect(flex()).toEqual(["540 1 540px", "460 1 460px"]);
  expect(JSON.parse(localStorage.getItem("agion-pane-sizes")!)).toEqual({
    "a b": { widths: [540, 460], scrolls: false },
  });
  fireEvent.doubleClick(edge);
  expect(flex()).toEqual(["", ""]);
  localStorage.clear();
});

test("a pair comes back at the next start, and a drag outside changes nothing", async () => {
  localStorage.setItem("agion-splits", JSON.stringify([["b", "a"]]));
  someConversations();
  await opened();
  await screen.findByText("Bonjour Budget");
  const titles = screen.getAllByRole("main").map((pane) => pane.dataset.session);
  expect(titles).toEqual(["b", "a"]);
  dragTo("Budget", 50)();
  expect(screen.getAllByRole("main")).toHaveLength(2);
  localStorage.clear();
});

test("going back to a message returns its text, once confirmed", async () => {
  backend.get_session = withPage;
  backend.list_backups = () => [];
  backend.rewind_session = () => SESSION;
  const field = await opened();
  const text = withPage().messages[0].content;
  fireEvent.click(await screen.findByRole("button", { name: "Revenir ici" }));
  const dialog = await screen.findByRole("dialog");
  expect(called("rewind_session")).toHaveLength(0);
  backend.get_session = () => SESSION;
  fireEvent.click(within(dialog).getByRole("button", { name: "Revenir ici" }));
  await waitFor(() => expect(field.value).toBe(text));
  expect(called("rewind_session")[0][1]).toEqual({
    id: "a",
    messageId: withPage().messages[0].id,
  });
});

test("a conversation is duplicated from a message, and the copy opens", async () => {
  backend.get_session = ({ id }) => ({ ...withPage(), id: id as string });
  backend.list_backups = () => [];
  backend.duplicate_session = () => ({ ...withPage(), id: "copie" });
  await opened();
  fireEvent.click(await screen.findByRole("button", { name: "Dupliquer d'ici" }));
  await waitFor(() => expect(called("get_session").at(-1)![1]).toEqual({ id: "copie" }));
  expect(called("duplicate_session")[0][1]).toEqual({ id: "a", before: withPage().messages[0].id });
});

test("a conversation moves to its own git copy once confirmed", async () => {
  backend.start_worktree = () => ({ ...SESSION, worktree: "/copies/a", branch: "agion/a" });
  await opened();
  fireEvent.click(screen.getByTitle("Dossier de travail"));
  fireEvent.click(screen.getByRole("button", { name: "Travailler dans une copie git" }));
  const dialog = await screen.findByRole("dialog");
  expect(called("start_worktree")).toHaveLength(0);
  fireEvent.click(within(dialog).getByRole("button", { name: "Créer la copie" }));
  await screen.findByText("La conversation travaille dans sa copie.");
  expect(called("start_worktree")[0][1]).toEqual({ id: "a" });
});

test("each conversation keeps its own side panel, and its site never opens the terminal by itself", async () => {
  backend.list_sessions = () =>
    ["a", "b"].map((id) => ({
      id,
      title: id === "a" ? "Site perso" : "Budget",
      created_at: 0,
      updated_at: id === "a" ? 2 : 1,
      message_count: 1,
      preview: "",
    }));
  backend.get_session = ({ id }) => ({ ...(id === "a" ? withPage() : SESSION), id: id as string });
  backend.list_backups = () => [];
  backend.live_page = () => "http://127.0.0.1:5000/site/index.html";
  backend.agent_commands = ({ sessionId }) =>
    sessionId === "a"
      ? [
          {
            job_id: 7,
            command: "npm run dev",
            running: true,
            exit_code: null,
            output: "\x1b[32mprêt\x1b[0m",
          },
        ]
      : [];
  backend.stop_agent_command = () => undefined;
  await opened();
  fireEvent.click(await screen.findByRole("button", { name: "Voir la page" }));
  await screen.findByTitle("Aperçu de site/index.html");

  emit("agion://agent", { type: "run_started", session_id: "a", messages: [] });
  const result = {
    job_id: 7,
    command: "npm run dev",
    running: true,
    output: "http://localhost:5173/",
  };
  emit("agion://agent", {
    type: "message",
    session_id: "a",
    message: {
      id: "t2",
      role: "tool",
      content: JSON.stringify({ ok: true, result }),
      created_at: 40,
      meta: { tool: "run_command", risk: "shell", summary: "npm run dev" },
    },
  });
  // The new address reached the preview: the message was read, and nothing opened below.
  await screen.findByTitle("Aperçu de http://localhost:5173/");
  expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();

  // Opened by the user, it has the output of the site one click away.
  fireEvent.click(screen.getByRole("button", { name: "Terminal" }));
  const terminal = await screen.findByRole("region", { name: "Terminal" });
  fireEvent.click(await within(terminal).findByRole("button", { name: "npm run dev" }));
  expect((await within(terminal).findByText(/prêt/)).textContent).toBe("$ npm run dev\nprêt");

  const list = screen.getByRole("navigation", { name: "Conversations" });
  const row = (title: string) => within(list).getByText(title);
  fireEvent.click(row("Budget"));
  await waitFor(() => expect(screen.queryByTitle(/^Aperçu de/)).toBeNull());
  expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
  fireEvent.click(row("Site perso"));
  await screen.findByTitle(/^Aperçu de/);
  fireEvent.click(await screen.findByRole("button", { name: "npm run dev" }));
  // Closing the panel leaves the site running: only its own button stops it.
  fireEvent.click(screen.getByRole("button", { name: "Fermer le terminal" }));
  expect(screen.queryByRole("region", { name: "Terminal" })).toBeNull();
  expect(called("stop_agent_command")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "Terminal" }));
  fireEvent.click(await screen.findByRole("button", { name: "npm run dev" }));
  fireEvent.click(screen.getByRole("button", { name: "Arrêter ce qui tourne dans cet onglet" }));
  await waitFor(() => expect(called("stop_agent_command")[0][1]).toEqual({ jobId: 7 }));
});

test("the side panel stays that of its conversation when the other one is used", async () => {
  localStorage.setItem("agion-splits", JSON.stringify([["a", "b"]]));
  someConversations();
  const plain = backend.get_session;
  backend.get_session = (args) => (args.id === "a" ? withPage() : plain(args));
  backend.live_page = () => "http://127.0.0.1:5000/site/index.html";
  await opened();
  await screen.findByText("Bonjour Budget");
  fireEvent.click(await screen.findByRole("button", { name: "Voir la page" }));
  await screen.findByTitle("Aperçu de site/index.html");

  // Closing it would change the width of both conversations at each click.
  const [left, right] = screen.getAllByRole("main");
  fireEvent.pointerDown(right);
  fireEvent.focus(within(right).getByLabelText("Message"));
  await waitFor(() => expect(right.className).toContain("is-focused"));
  expect(left.className).not.toContain("is-focused");
  expect(screen.getByTitle("Aperçu de site/index.html")).toBeTruthy();
  localStorage.clear();
});

test("the microphone without its model offers the setting, and opens it there", async () => {
  backend.voice_status = () => ({
    state: "missing",
    model: "large-v3",
    size: 574_041_195,
    done: 0,
  });
  await opened();
  fireEvent.click(screen.getByRole("button", { name: "Dicter" }));
  await screen.findByRole("dialog", { name: "Il manque le model de la dictée" });
  fireEvent.click(screen.getByRole("button", { name: "Ouvrir les réglages" }));
  const title = await screen.findByRole("heading", { name: "Moteur" });
  expect(title.closest(".is-sought")).toBeTruthy();
  expect(await screen.findByRole("button", { name: "Télécharger le model" })).toBeTruthy();
});

test("what was dictated lands in the message, after what is already written", async () => {
  backend.voice_status = () => ({ state: "ready", model: "large-v3", size: null, done: 0 });
  backend.voice_start = () => null;
  backend.voice_transcribe = (args) => ({ text: args.last ? "corrige la page." : "corrige" });
  const node = () => ({ connect() {}, disconnect() {}, gain: {} });
  let worklet: { port: { onmessage?: (event: { data: Float32Array }) => void } } | undefined;
  vi.stubGlobal(
    "AudioContext",
    class {
      state = "running";
      audioWorklet = { addModule: async () => {} };
      resume = async () => {};
      close = async () => {};
      createMediaStreamSource = node;
      createAnalyser = node;
      createGain = node;
    },
  );
  vi.stubGlobal(
    "AudioWorkletNode",
    class {
      port = {};
      connect() {}
      disconnect() {}
      constructor() {
        worklet = this;
      }
    },
  );
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: { getUserMedia: async () => ({ getTracks: () => [], getAudioTracks: () => [] }) },
  });
  const field = await opened();
  fireEvent.change(field, { target: { value: "Bonjour," } });
  fireEvent.click(screen.getByRole("button", { name: "Dicter" }));
  const stop = await screen.findByRole("button", { name: "Arrêter la dictée" });
  worklet!.port.onmessage!({ data: new Float32Array(4096).fill(0.2) });
  fireEvent.click(stop);
  await waitFor(() => expect(field.value).toBe("Bonjour, corrige la page."));
});

/** A conversation where the agent answered with a picture. */
const TALK: Session = {
  ...SESSION,
  messages: [
    { id: "one", role: "user", content: "Dessine un chat", created_at: 0 },
    { id: "two", role: "assistant", content: "Le voici : ![chat](/tmp/chat.png)", created_at: 0 },
  ],
};

test("earlier messages are quoted in the next one, and come back when it is refused", async () => {
  backend.get_session = () => TALK;
  backend.preview_file = () => {
    throw "illisible";
  };
  backend.send_message = () => {
    throw "Quatre conversations génèrent déjà.";
  };
  const field = await opened();
  const [first, second] = await screen.findAllByRole("button", { name: "Citer" });
  fireEvent.click(first);
  fireEvent.click(first);
  fireEvent.click(second);
  const quotes = () => screen.queryAllByRole("button", { name: "Retirer la citation" });
  expect(quotes()).toHaveLength(2);
  expect(document.activeElement).toBe(field);

  // Erasing in the empty field takes the last one.
  fireEvent.keyDown(field, { key: "Backspace" });
  expect(quotes()).toHaveLength(1);

  write(field, "En plus grand");
  await screen.findByText("Quatre conversations génèrent déjà.");
  expect(called("send_message")[0][1]).toMatchObject({
    content: "En plus grand",
    quotes: [{ id: "one", role: "user", text: "Dessine un chat" }],
  });
  await waitFor(() => expect(quotes()).toHaveLength(1));
});

test("a passage is quoted in another conversation, and leads back to where it comes from", async () => {
  someConversations();
  const field = await opened();
  fireEvent.click(await screen.findByRole("button", { name: "Citer ailleurs" }));
  const search = await screen.findByLabelText("Chercher une conversation");
  fireEvent.change(search, { target: { value: "budget" } });
  fireEvent.keyDown(search, { key: "Enter" });

  await screen.findByText("Bonjour Budget");
  const tag = await screen.findByRole("button", { name: /Bonjour Site perso/ });
  expect(tag.textContent).toContain("Bonjour Site perso");
  write(field.isConnected ? field : screen.getByLabelText("Message"), "Comme ici");
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  expect(called("send_message")[0][1]).toMatchObject({
    sessionId: "b",
    quotes: [{ id: "m-a", text: "Bonjour Site perso", session: { id: "a", title: "Site perso" } }],
  });

  // The message sent keeps it, and a click goes there.
  const { content, quotes } = called("send_message")[0][1] as { content: string; quotes: Quote[] };
  emit("agion://agent", {
    session_id: "b",
    type: "run_started",
    messages: [{ id: "sent", role: "user", content, created_at: 1, meta: { quotes } }],
  });
  fireEvent.click(await screen.findByRole("button", { name: /Bonjour Site perso/ }));
  await waitFor(() =>
    expect(document.querySelector('[data-message="m-a"]')?.className).toContain("is-found"),
  );
});

test("a picture of the conversation is saved where the user says", async () => {
  backend.get_session = () => TALK;
  backend.preview_file = () => ({
    name: "chat.png",
    kind: "image",
    content: "data:image/png;base64,AA==",
  });
  backend.save_copy = () => "/Users/moi/Images/chat.png";
  await opened();
  fireEvent.click(await screen.findByRole("button", { name: "Enregistrer l'image sous…" }));
  expect(await screen.findByText("Image enregistrée : /Users/moi/Images/chat.png")).toBeTruthy();

  fireEvent.contextMenu(screen.getByAltText("chat"), { clientX: 10, clientY: 10 });
  fireEvent.click(screen.getByRole("menuitem", { name: "Enregistrer sous…" }));
  expect(screen.queryByRole("menu")).toBeNull();
  await waitFor(() => expect(called("save_copy")).toHaveLength(2));
  expect(called("save_copy")[1][1]).toEqual({ path: "/tmp/chat.png", sessionId: "a" });
});

const ADVICE = {
  device: "Portable",
  tokens: 200_000,
  shortened: 10_000,
  cost: null,
  currency: "",
  summary_tokens: 90_000,
};

test("a heavy conversation of another computer asks before the first message", async () => {
  backend.resume_advice = () => ADVICE;
  backend.send_message = () => null;
  const field = await opened();
  write(field, "La suite");
  expect(await screen.findByText(/vient de « Portable »/)).toBeTruthy();
  expect(called("send_message")).toHaveLength(0);

  // Escape sends nothing and gives the text back.
  fireEvent.keyDown(window, { key: "Escape" });
  await waitFor(() => expect(field.value).toBe("La suite"));
  expect(called("send_message")).toHaveLength(0);

  // A failure to shorten sends nothing either.
  backend.compact_session = () => {
    throw "compaction impossible";
  };
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(await screen.findByText("Compacter sans model (recommandé)"));
  expect(await screen.findByText("compaction impossible")).toBeTruthy();
  await waitFor(() => expect(field.value).toBe("La suite"));
  expect(called("send_message")).toHaveLength(0);
  expect(called("resume_decided")).toHaveLength(0);

  backend.compact_session = () => ({ summarized_messages: 8, before: 200_000, after: 10_000 });
  backend.resume_decided = () => undefined;
  fireEvent.keyDown(field, { key: "Enter" });
  fireEvent.click(await screen.findByText("Compacter sans model (recommandé)"));
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  expect(called("compact_session").at(-1)![1]).toMatchObject({ withoutModel: true });
  expect(called("resume_decided")).toHaveLength(1);
  expect(called("send_message")[0][1]).toMatchObject({ content: "La suite" });
});

test("going on with the whole conversation compacts nothing", async () => {
  backend.resume_advice = () => ADVICE;
  backend.resume_decided = () => undefined;
  backend.send_message = () => null;
  write(await opened(), "La suite");
  fireEvent.click(await screen.findByText("Continuer en entier"));
  await waitFor(() => expect(called("send_message")).toHaveLength(1));
  expect(called("compact_session")).toHaveLength(0);
});

test("what another computer wrote shows at once", async () => {
  await opened();
  backend.get_session = () => ({
    ...SESSION,
    messages: [{ id: "m1", role: "user", content: "Écrit ailleurs", created_at: 0 }],
  });
  emit("agion://sessions", ["a", "inconnue"]);
  expect(await screen.findByText("Écrit ailleurs")).toBeTruthy();
});
