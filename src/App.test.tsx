// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AppInfo, BackupInfo, Config, ServerStatus, Session } from "./lib/types";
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
  sendNotification: vi.fn(),
  onAction: async () => ({ unregister: async () => {} }),
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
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
    attachments: [],
  });
  await waitFor(() => expect(field.value).toBe("Bonjour"));
});

test("a message written during a run waits, then goes back to the composer if the run never read it", async () => {
  let sent = 0;
  // The first message starts the run, the next ones wait for it.
  backend.send_message = () => sent++ > 0;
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

test("a waiting message leaves the list once the run takes it", async () => {
  let sent = 0;
  backend.send_message = () => sent++ > 0;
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
  const always = { tool: "write_file", target: "", folder: "", label: "l'outil « Écrire »" };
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
