// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { keyIn, knownKey } from "./remote";

const KEY = "0123456789abcdef".repeat(4);

beforeEach(() => {
  localStorage.clear();
  history.replaceState(null, "", "/");
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

/** A server that keeps its stream open, and answers commands with what `answers` holds. */
function server(answers: Record<string, unknown>) {
  let say!: (line: object) => void;
  const asked: { path: string; key: string | undefined; body: unknown }[] = [];
  const fetched = vi.fn((path: string, init: RequestInit) => {
    const key = (init.headers as Record<string, string>)["x-agion-key"];
    asked.push({ path, key, body: init.body });
    if (key !== KEY) return Promise.resolve(Response.json("Clé d'accès refusée.", { status: 401 }));
    if (path.startsWith("/api/events")) {
      const stream = new ReadableStream<Uint8Array>({
        start(to) {
          say = (line) => to.enqueue(new TextEncoder().encode(`${JSON.stringify(line)}\n`));
          say({ start: "one", n: 4 });
        },
      });
      return Promise.resolve(new Response(stream));
    }
    return Promise.resolve(Response.json(answers[path.replace("/api/invoke/", "")] ?? null));
  });
  vi.stubGlobal("fetch", fetched);
  return { asked, say: (line: object) => say(line) };
}

interface Bridge {
  invoke: (name: string, args?: Record<string, unknown>) => Promise<unknown>;
  transformCallback: (callback: (data: unknown) => void) => number;
}
const bridge = () => (window as unknown as { __TAURI_INTERNALS__: Bridge }).__TAURI_INTERNALS__;

test("the key leaves the address once it is known", () => {
  location.hash = KEY;
  expect(knownKey()).toBe(KEY);
  expect(location.href).not.toContain(KEY);
  expect(knownKey()).toBe(KEY);
});

test("the whole address is as good as its key", () => {
  expect(keyIn(` http://127.0.0.1:18791/#${KEY}\n`)).toBe(KEY);
  expect(keyIn(KEY)).toBe(KEY);
});

test("a refused key opens nothing and is not kept", async () => {
  server({});
  const { connect } = await import("./remote");
  await expect(connect("wrong")).rejects.toBe("Clé d'accès refusée.");
  expect(localStorage.length).toBe(0);
});

test("commands go to the server, events come back to who listens", async () => {
  const { asked, say } = server({ list_sessions: ["a"] });
  const { connect } = await import("./remote");
  await connect(KEY);

  expect(await bridge().invoke("list_sessions", { all: true })).toEqual(["a"]);
  expect(asked.at(-1)).toMatchObject({ path: "/api/invoke/list_sessions", body: '{"all":true}' });
  // What belongs to a window never leaves the browser.
  await expect(bridge().invoke("plugin:window|close")).rejects.toBeTruthy();
  expect(asked.at(-1)!.path).toBe("/api/invoke/list_sessions");

  const heard = vi.fn();
  const handler = bridge().transformCallback(heard);
  const id = await bridge().invoke("plugin:event|listen", { event: "agion://agent", handler });
  say({ n: 5, event: "agion://agent", payload: { text: "é" } });
  say({ n: 6, event: "agion://config", payload: null });
  await vi.waitFor(() =>
    expect(heard.mock.calls).toEqual([[{ event: "agion://agent", id, payload: { text: "é" } }]]),
  );

  // The text of a terminal comes by a channel, in bytes.
  const typed = vi.fn();
  const channel = bridge().transformCallback(typed);
  say({ n: 7, channel, index: 0, bytes: btoa("ls") });
  await vi.waitFor(() => expect(typed).toHaveBeenCalled());
  const { message } = typed.mock.calls[0][0] as { message: ArrayBuffer };
  expect(new TextDecoder().decode(message)).toBe("ls");
});

test("a click on a notification of the browser opens its conversation", async () => {
  const shown: { onclick?: () => void }[] = [];
  class Shown {
    constructor() {
      shown.push(this);
    }
  }
  vi.stubGlobal("Notification", Shown);
  vi.stubGlobal("focus", vi.fn());
  server({});
  const { connect } = await import("./remote");
  await connect(KEY);

  const told = vi.fn();
  const id = bridge().transformCallback(told);
  const register = "plugin:notification|register_listener";
  await bridge().invoke(register, { event: "actionPerformed", handler: { id } });
  const options = { extra: { session: "s1" } } as NotificationOptions;
  new window.Notification("Veille", options);
  shown[0].onclick?.();
  expect(told).toHaveBeenCalledWith({
    index: 0,
    message: { actionId: "tap", notification: options },
  });
});
