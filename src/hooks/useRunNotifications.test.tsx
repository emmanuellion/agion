// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ApprovalRequest, SessionSummary } from "../lib/types";
import type { RunMark } from "./useAgentRun";
import { useRunNotifications } from "./useRunNotifications";

const plugin = vi.hoisted(() => ({
  granted: true,
  answer: "granted",
  tap: (_event: unknown) => {},
}));
const isPermissionGranted = vi.fn(async () => plugin.granted);
const requestPermission = vi.fn(async () => plugin.answer);
const notifyUser = vi.fn(async (..._note: string[]) => {});
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: () => isPermissionGranted(),
  requestPermission: () => requestPermission(),
  onAction: async (callback: (event: unknown) => void) => {
    plugin.tap = callback;
    return { unregister: async () => {} };
  },
}));
const heard: Record<string, (event: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, callback: (event: { payload: unknown }) => void) => {
    heard[name] = callback;
    return () => void delete heard[name];
  },
}));
let visible = true;
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ isVisible: async () => visible }),
}));
const showWindow = vi.fn(async () => {});
vi.mock("../lib/api", () => ({
  api: {
    showWindow: () => showWindow(),
    notifyUser: (...note: string[]) => notifyUser(...note),
  },
}));

const sessions = [
  { id: "a", title: "Courses" },
  { id: "b", title: "Rapport" },
] as SessionSummary[];
const approval = { session_id: "b", call_id: "c1", summary: "Envoyer le mail" } as ApprovalRequest;

let focused = false;
beforeEach(() => {
  focused = false;
  visible = true;
  plugin.granted = true;
  plugin.answer = "granted";
  vi.spyOn(document, "hasFocus").mockImplementation(() => focused);
  vi.clearAllMocks();
});
afterEach(() => vi.restoreAllMocks());

function setup(onOpen = vi.fn()) {
  return renderHook(
    ({ runs, failed }: { runs: Record<string, RunMark>; failed: boolean }) =>
      useRunNotifications(runs, sessions, () => failed, onOpen),
    { initialProps: { runs: {}, failed: false } },
  );
}

test("in the background, a waiting approval and a finished run each notify once", async () => {
  const { rerender } = setup();
  rerender({ runs: { b: { state: "running" } }, failed: false });
  rerender({ runs: { b: { state: "running", approval } }, failed: false });
  rerender({ runs: { b: { state: "running", approval } }, failed: false });
  rerender({ runs: { b: { state: "running" } }, failed: false });
  rerender({ runs: { b: { state: "failed" } }, failed: false });
  await act(async () => {});
  expect(notifyUser.mock.calls).toEqual([
    ["Rapport", "Attend ta validation : Envoyer le mail", "b"],
    ["Rapport", "Terminée sur une erreur.", "b"],
  ]);
});

test("the conversation on screen finishing notifies too, with its outcome", async () => {
  const { rerender } = setup();
  rerender({ runs: { a: { state: "running" } }, failed: false });
  rerender({ runs: {}, failed: false });
  rerender({ runs: { a: { state: "running" } }, failed: false });
  rerender({ runs: {}, failed: true });
  await act(async () => {});
  expect(notifyUser.mock.calls.map(([, body]) => body)).toEqual([
    "Réponse prête.",
    "Terminée sur une erreur.",
  ]);
});

test("nothing is sent while the window has the focus, and permission waits for a first notification", async () => {
  plugin.granted = false;
  const { rerender } = setup();
  focused = true;
  rerender({ runs: { b: { state: "running" } }, failed: false });
  rerender({ runs: { b: { state: "done" } }, failed: false });
  await act(async () => {});
  expect(isPermissionGranted).not.toHaveBeenCalled();
  expect(notifyUser).not.toHaveBeenCalled();

  focused = false;
  plugin.answer = "denied";
  rerender({ runs: { b: { state: "running" } }, failed: false });
  rerender({ runs: { b: { state: "done" } }, failed: false });
  await act(async () => {});
  expect(requestPermission).toHaveBeenCalledTimes(1);
  expect(notifyUser).not.toHaveBeenCalled();
});

test("a hidden window that says it has the focus still notifies", async () => {
  const { rerender } = setup();
  focused = true;
  visible = false;
  rerender({ runs: { b: { state: "running" } }, failed: false });
  rerender({ runs: { b: { state: "done" } }, failed: false });
  await act(async () => {});
  expect(notifyUser).toHaveBeenCalledTimes(1);
});

test("a click on a notification opens its conversation and brings the window back", async () => {
  const onOpen = vi.fn();
  setup(onOpen);
  await act(async () => {});
  act(() => plugin.tap({ actionId: "tap", notification: { extra: { session: "b" } } }));
  expect(onOpen).toHaveBeenCalledWith("b");
  await act(async () => {});
  // Shown by the backend: a window put away does not come back by being given the focus.
  expect(showWindow).toHaveBeenCalledTimes(1);
});

test("a click heard by the backend opens its conversation, until the app goes", async () => {
  const onOpen = vi.fn();
  const { unmount } = setup(onOpen);
  await act(async () => {});
  act(() => heard["agion://open"]({ payload: "b" }));
  expect(onOpen).toHaveBeenCalledWith("b");
  unmount();
  await act(async () => {});
  expect(heard["agion://open"]).toBeUndefined();
});
