// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { Session, SessionSummary } from "../lib/types";
import { api } from "../lib/api";
import { useSessions } from "./useSessions";
import { useShortcuts } from "./useShortcuts";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("../lib/api", () => ({
  api: {
    listSessions: vi.fn(),
    getSession: vi.fn(),
    createSession: vi.fn(),
    deleteSession: vi.fn(),
    setSessionWorkspace: vi.fn(),
  },
  errorMessage: String,
}));

const mocked = vi.mocked(api);
const session = (id: string, workspace: string | null = null) =>
  ({ id, workspace, title: id, messages: [], usage: {} }) as unknown as Session;
const summary = (id: string) => ({ id, title: id }) as unknown as SessionSummary;

beforeEach(() => vi.clearAllMocks());

test("an empty list at start creates a conversation and shows it", async () => {
  mocked.createSession.mockResolvedValue(session("new"));
  mocked.listSessions.mockResolvedValue([summary("new")]);
  const { result } = renderHook(() => useSessions(vi.fn(), undefined));
  await act(() => result.current.start([]));
  expect(result.current.currentId).toBe("new");
  expect(result.current.sessions).toEqual([summary("new")]);
});

test("deleting the conversation on screen opens the first one left, and can be undone", async () => {
  mocked.getSession.mockImplementation(async (id) => session(id));
  const toast = vi.fn();
  const { result } = renderHook(() => useSessions(toast, undefined));
  await act(() => result.current.start([summary("a"), summary("b")]));
  // Still on the disk, so still listed by the backend.
  mocked.listSessions.mockResolvedValue([summary("a"), summary("b")]);
  await act(() => result.current.deleteSessions(["a"]));
  expect(result.current.currentId).toBe("b");
  expect(result.current.sessions).toEqual([summary("b")]);
  expect(mocked.deleteSession).not.toHaveBeenCalled();

  await act(async () => toast.mock.lastCall![2].run());
  expect(result.current.sessions).toEqual([summary("a"), summary("b")]);
  expect(result.current.currentId).toBe("a");

  // Not undone in time: the files go.
  await act(() => result.current.deleteSessions(["a"]));
  await act(async () => toast.mock.lastCall![2].onLapse());
  expect(mocked.deleteSession).toHaveBeenCalledWith("a");
});

test("a new conversation keeps the folder of the one on screen, and failures become toasts", async () => {
  const toast = vi.fn();
  mocked.getSession.mockResolvedValue(session("a", "C:/projet"));
  const { result } = renderHook(() => useSessions(toast, undefined));
  await act(() => result.current.start([summary("a")]));

  mocked.createSession.mockResolvedValue(session("new"));
  mocked.setSessionWorkspace.mockResolvedValue(session("new", "C:/projet"));
  mocked.listSessions.mockResolvedValue([summary("new"), summary("a")]);
  await act(() => result.current.newChat());
  expect(mocked.setSessionWorkspace).toHaveBeenCalledWith("new", "C:/projet");
  expect(result.current.currentId).toBe("new");

  // A free talk has no folder to take.
  mocked.setSessionWorkspace.mockClear();
  await act(() => result.current.newChat(undefined, true));
  expect(mocked.createSession).toHaveBeenLastCalledWith(true);
  expect(mocked.setSessionWorkspace).not.toHaveBeenCalled();

  mocked.createSession.mockRejectedValue("disque plein");
  await act(() => result.current.newChat());
  expect(toast).toHaveBeenCalledWith("error", "disque plein");
});

test("a new conversation left without a message comes back instead of a second one", async () => {
  mocked.getSession.mockImplementation(async (id) => session(id));
  mocked.createSession.mockResolvedValue(session("new"));
  mocked.listSessions.mockResolvedValue([summary("a")]);
  const { result } = renderHook(() => useSessions(vi.fn(), undefined));
  await act(() => result.current.start([summary("a")]));
  await act(() => result.current.newChat());
  await act(async () => result.current.selectSession("a"));
  await act(() => result.current.newChat());
  expect(result.current.currentId).toBe("new");
  expect(mocked.createSession).toHaveBeenCalledTimes(1);

  // Listed: it has its first message.
  mocked.listSessions.mockResolvedValue([summary("new"), summary("a")]);
  await act(() => result.current.editSessions());
  await act(() => result.current.newChat());
  expect(mocked.createSession).toHaveBeenCalledTimes(2);
});

test("shortcuts run on Ctrl or Cmd only, and leave other keys to the page", () => {
  const palette = vi.fn();
  renderHook(() => useShortcuts({ k: palette }));
  const press = (init: KeyboardEventInit) => {
    const event = new KeyboardEvent("keydown", { cancelable: true, ...init });
    window.dispatchEvent(event);
    return event.defaultPrevented;
  };
  expect(press({ key: "k" })).toBe(false);
  expect(press({ key: "K", ctrlKey: true })).toBe(true);
  expect(press({ key: "x", metaKey: true })).toBe(false);
  expect(palette).toHaveBeenCalledTimes(1);
});

test("shortcuts are ignored while a dialog is open", () => {
  const palette = vi.fn();
  renderHook(() => useShortcuts({ k: palette }));
  const dialog = document.body.appendChild(document.createElement("div"));
  dialog.setAttribute("role", "dialog");
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true }));
  dialog.remove();
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true }));
  expect(palette).toHaveBeenCalledTimes(1);
});

test("a slow conversation opened before a fast one does not replace it", async () => {
  mocked.getSession.mockResolvedValueOnce(session("c"));
  const { result } = renderHook(() => useSessions(vi.fn(), undefined));
  await act(() => result.current.start([summary("c")]));

  let slow: (value: Session) => void = () => {};
  mocked.getSession.mockReturnValueOnce(new Promise((resolve) => (slow = resolve)));
  mocked.getSession.mockResolvedValueOnce(session("b"));
  act(() => result.current.selectSession("a"));
  act(() => result.current.selectSession("b"));
  await act(async () => {});
  expect(result.current.currentId).toBe("b");
  await act(async () => slow(session("a")));
  expect(result.current.currentId).toBe("b");
});

test("the list is read again while a run lasts, so its conversation changes day", async () => {
  vi.useFakeTimers();
  try {
    mocked.listSessions.mockResolvedValue([{ ...summary("a"), updated_at: 1 }]);
    const { result } = renderHook(() => useSessions(vi.fn(), undefined));
    await act(() => vi.advanceTimersByTimeAsync(0));
    mocked.listSessions.mockResolvedValue([{ ...summary("a"), updated_at: 2 }]);
    await act(() => vi.advanceTimersByTimeAsync(60_000));
    expect(result.current.sessions[0].updated_at).toBe(2);
  } finally {
    vi.useRealTimers();
  }
});
