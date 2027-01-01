/**
 * Agion in a browser, on a server without a window (src-tauri/src/remote.rs).
 * This stands where Tauri puts its own bridge, so that the rest of the
 * interface runs as it is: commands go over HTTP, events come back in one
 * stream, and what only a computer with a screen does is done by the browser.
 */

const STORED_KEY = "agion-access-key";
/** The server speaks every 15 s: past this, the connection is dead. */
const SILENCE = 40_000;
const RETRY = 2_000;

/** What the browser has to show for the server: a choice, or how the connection goes. */
export type Asked =
  | { kind: "folder" | "file"; extensions: string[]; answer: (path: string | null) => void }
  | { kind: "sign-in"; url: string };

export interface RemoteState {
  lost: boolean;
  asked: Asked | null;
  /** Files on their way to the server. */
  sending: number;
  error: string | null;
}

let state: RemoteState = { lost: false, asked: null, sending: 0, error: null };
const watchers = new Set<() => void>();

export const remoteState = () => state;
export function watchRemote(watcher: () => void) {
  watchers.add(watcher);
  return () => void watchers.delete(watcher);
}
export function setRemote(patch: Partial<RemoteState>) {
  state = { ...state, ...patch };
  for (const watcher of watchers) watcher();
}

let accessKey = "";

/** The key of the address, then the one kept. It leaves the address: a history or a copy would show it. */
export function knownKey(): string {
  const given = location.hash.slice(1).trim();
  if (/^[0-9a-f]{32,}$/i.test(given)) {
    localStorage.setItem(STORED_KEY, given);
    history.replaceState(null, "", location.pathname);
  }
  return localStorage.getItem(STORED_KEY) ?? "";
}

/** Someone pastes the whole address as easily as the key at its end. */
export const keyIn = (text: string) => text.trim().split("#").pop() ?? "";

const LOST = "Connexion au serveur perdue. Agion réessaie.";

async function ask(path: string, init: RequestInit = {}): Promise<Response> {
  const headers = { ...(init.headers as Record<string, string>), "x-agion-key": accessKey };
  let response: Response;
  try {
    response = await fetch(path, { ...init, headers });
  } catch {
    throw LOST;
  }
  if (response.ok) return response;
  // The key was changed on the server: the page asks for the new one.
  if (response.status === 401 && connected) location.reload();
  throw await response.json().catch(() => `Erreur ${response.status} du serveur.`);
}

/** As Tauri writes arguments: what knows how to cross says so itself (a Channel). */
function written(args: unknown): string {
  return JSON.stringify(args ?? {}, (_, value: unknown) => {
    if (value instanceof Map) return Object.fromEntries(value);
    if (value instanceof ArrayBuffer) return [...new Uint8Array(value)];
    if (ArrayBuffer.isView(value)) return [...new Uint8Array(value.buffer)];
    return value;
  });
}

async function command(name: string, args: unknown): Promise<unknown> {
  const response = await ask(`/api/invoke/${encodeURIComponent(name)}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: written(args),
  });
  const raw = response.headers.get("content-type") === "application/octet-stream";
  return raw ? response.arrayBuffer() : response.json();
}

// ---- What comes from the server ----

interface Line {
  n: number;
  start?: string;
  event?: string;
  payload?: unknown;
  channel?: number;
  index?: number;
  json?: unknown;
  bytes?: string;
}

const callbacks = new Map<number, (data: unknown) => void>();
const listeners = new Map<number, { event: string; handler: number }>();
let connected = false;
let place: { start: string; seen: number } | null = null;

function emit(event: string, payload: unknown) {
  for (const [id, listener] of [...listeners]) {
    if (listener.event === event) callbacks.get(listener.handler)?.({ event, id, payload });
  }
}

function receive(line: Line) {
  if (line.start) {
    place = { start: line.start, seen: line.n };
    return;
  }
  if (place) place.seen = line.n;
  if (line.event === "agion://sign-in") {
    setRemote({ asked: { kind: "sign-in", url: String(line.payload) } });
  } else if (line.event) {
    emit(line.event, line.payload);
  } else if (line.channel !== undefined) {
    const message =
      line.bytes === undefined
        ? line.json
        : Uint8Array.from(atob(line.bytes), (letter) => letter.charCodeAt(0)).buffer;
    callbacks.get(line.channel)?.({ index: line.index, message });
  }
}

/** Reads the stream to its end. `ready` once the server said where it starts. */
async function follow(ready: () => void) {
  const stop = new AbortController();
  let timer = 0;
  const alive = () => {
    window.clearTimeout(timer);
    timer = window.setTimeout(() => stop.abort(), SILENCE);
  };
  alive();
  try {
    const from = place ? `?start=${place.start}&seen=${place.seen}` : "";
    const response = await fetch(`/api/events${from}`, {
      headers: { "x-agion-key": accessKey },
      signal: stop.signal,
    });
    // Agion started again, or too much was missed: the page begins again too.
    if (response.status === 410 || (response.status === 401 && connected)) return location.reload();
    if (!response.ok || !response.body) throw new Error(`status ${response.status}`);
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let rest = "";
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      alive();
      const lines = (rest + decoder.decode(value, { stream: true })).split("\n");
      rest = lines.pop() ?? "";
      for (const text of lines) {
        if (!text) continue;
        const line = JSON.parse(text) as Line;
        try {
          receive(line);
        } catch (cause) {
          // One listener that fails does not cut the others from the server.
          reportError(cause);
        }
        if (line.start) ready();
      }
    }
  } finally {
    window.clearTimeout(timer);
  }
}

/** Follows the server for as long as the page is open. Resolves once it is followed. */
function stayConnected(): Promise<void> {
  return new Promise((resolve) => {
    const ready = () => {
      setRemote({ lost: false });
      resolve();
    };
    const again = async () => {
      for (;;) {
        await follow(ready).catch(() => undefined);
        setRemote({ lost: true });
        await new Promise((wait) => window.setTimeout(wait, RETRY));
      }
    };
    void again();
  });
}

// ---- What the window of the app does, done by the browser ----

/** Sends files of this computer to the server. Gives their paths there. */
async function send(files: File[]): Promise<string[]> {
  setRemote({ sending: state.sending + files.length, error: null });
  try {
    const paths: string[] = [];
    for (const file of files) {
      const response = await ask(`/api/upload?name=${encodeURIComponent(file.name)}`, {
        method: "POST",
        body: file,
      });
      paths.push((await response.json()) as string);
    }
    return paths;
  } finally {
    setRemote({ sending: state.sending - files.length });
  }
}

function chooseHere(multiple: boolean): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = multiple;
    input.onchange = () => resolve([...(input.files ?? [])]);
    input.oncancel = () => resolve([]);
    input.click();
  });
}

const chooseThere = (kind: "folder" | "file", extensions: string[]) =>
  new Promise<string | null>((answer) => setRemote({ asked: { kind, extensions, answer } }));

async function download(args: Record<string, unknown>) {
  const info = (await command("local_path_info", args)) as {
    resolved: string;
    name: string;
    is_dir: boolean;
  };
  if (info.is_dir) throw `Ce dossier est sur le serveur : ${info.resolved}`;
  const response = await ask(`/api/file?path=${encodeURIComponent(info.resolved)}`);
  const address = URL.createObjectURL(await response.blob());
  const link = document.createElement("a");
  link.href = address;
  link.download = info.name;
  link.click();
  window.setTimeout(() => URL.revokeObjectURL(address), 60_000);
}

function openPage(address: string) {
  if (!/^(https?|mailto):/i.test(address)) throw "Adresse refusée.";
  window.open(address, "_blank", "noopener,noreferrer");
}

let nextListener = 1;
const title = document.title;

let clicked: number | null = null;
let clicks = 0;

/** The notification of the browser, whose click opens its conversation. */
function notifyClicks() {
  if (!("Notification" in window)) return;
  window.Notification = class extends Notification {
    constructor(heading: string, options?: NotificationOptions) {
      super(heading, options);
      this.onclick = () => {
        window.focus();
        if (clicked === null) return;
        const message = { actionId: "tap", notification: options };
        callbacks.get(clicked)?.({ index: clicks++, message });
      };
    }
  };
}

const HERE: Record<string, (args: Record<string, unknown>) => unknown> = {
  "plugin:event|listen": ({ event, handler }) => {
    const id = nextListener++;
    listeners.set(id, { event: String(event), handler: Number(handler) });
    return id;
  },
  "plugin:event|unlisten": ({ eventId }) => void listeners.delete(Number(eventId)),
  "plugin:opener|open_url": ({ url }) => openPage(String(url)),
  "plugin:window|is_visible": () => !document.hidden,
  "plugin:window|set_badge_count": ({ value }) => {
    document.title = value ? `(${String(value)}) ${title}` : title;
  },
  // Notifications are those of the browser: a click on one is told as the app tells it.
  "plugin:notification|is_permission_granted": () => null,
  "plugin:notification|register_listener": ({ handler }) => {
    clicked = (handler as { id: number }).id;
    clicks = 0;
  },
  "plugin:notification|remove_listener": ({ channelId }) => {
    if (clicked === channelId) clicked = null;
  },
  notify_user: ({ title, body, session }) => {
    const options = { body: String(body), extra: { session } };
    new Notification(String(title), options);
  },
  // The browser has its own zoom, and updates come with the installer.
  "plugin:webview|set_webview_zoom": () => null,
  update_ready: () => null,
  show_window: () => window.focus(),
  pick_folder: () => chooseThere("folder", []),
  pick_file: async ({ extensions, multiple }) => {
    // A model is chosen where it will be run; the rest comes from this computer.
    if (Array.isArray(extensions) && extensions.length > 0) {
      const path = await chooseThere("file", extensions as string[]);
      return path ? [path] : [];
    }
    return send(await chooseHere(multiple === true));
  },
  open_local_path: ({ path, sessionId }) => download({ path, sessionId }),
  // The browser asks where, when it is set to.
  save_copy: ({ path, sessionId }) => download({ path, sessionId }),
};

async function invoke(name: string, args: Record<string, unknown> = {}): Promise<unknown> {
  const here = Object.hasOwn(HERE, name) ? HERE[name] : undefined;
  if (here) return (await here(args)) ?? null;
  if (name.startsWith("plugin:")) throw "Indisponible dans le navigateur.";
  return command(name, args);
}

/** Files dropped on the page, told as the window of the app tells them. */
function watchDrops() {
  const carried = (event: DragEvent) => event.dataTransfer?.types.includes("Files") ?? false;
  const position = (event: DragEvent) => ({
    x: event.clientX * window.devicePixelRatio,
    y: event.clientY * window.devicePixelRatio,
  });
  let over = false;
  window.addEventListener("dragover", (event) => {
    if (!carried(event)) return;
    event.preventDefault();
    // Their names are not told before the drop.
    const paths = over ? undefined : [""];
    emit(over ? "tauri://drag-over" : "tauri://drag-enter", { paths, position: position(event) });
    over = true;
  });
  const leave = () => {
    if (over) emit("tauri://drag-leave", null);
    over = false;
  };
  window.addEventListener("dragleave", (event) => {
    if (event.relatedTarget === null) leave();
  });
  window.addEventListener("drop", (event) => {
    if (!carried(event)) return;
    event.preventDefault();
    const at = position(event);
    const files = [...(event.dataTransfer?.files ?? [])];
    leave();
    send(files).then(
      (paths) => emit("tauri://drag-drop", { paths, position: at }),
      (cause) => setRemote({ error: String(cause) }),
    );
  });
}

/** Opens Agion with this key. Rejects when the server refuses it. */
export async function connect(key: string) {
  accessKey = key;
  await command("get_config", {});
  localStorage.setItem(STORED_KEY, key);

  const bridge = {
    remote: true,
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
    invoke,
    transformCallback(callback?: (data: unknown) => void, once = false) {
      // Not a counter: two pages open at once must not answer for one another.
      const id = crypto.getRandomValues(new Uint32Array(1))[0];
      callbacks.set(id, (data) => {
        if (once) callbacks.delete(id);
        callback?.(data);
      });
      return id;
    },
    unregisterCallback: (id: number) => void callbacks.delete(id),
  };
  const events = {
    unregisterListener: (_: string, id: number) => {
      const listener = listeners.get(id);
      if (listener) callbacks.delete(listener.handler);
      listeners.delete(id);
    },
  };
  // Before the first command of the interface: nothing it starts may be missed.
  await stayConnected();
  connected = true;
  Object.assign(window, {
    __TAURI_INTERNALS__: bridge,
    __TAURI_EVENT_PLUGIN_INTERNALS__: events,
  });
  watchDrops();
  notifyClicks();
}

export const listFolder = (path: string | null, extensions: string[]) =>
  command("list_folder", { path, extensions }) as Promise<{
    path: string;
    parent: string | null;
    folders: string[];
    files: string[];
  }>;

export const finishSignIn = (url: string) => command("finish_sign_in", { url });
