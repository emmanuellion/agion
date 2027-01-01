// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { AgentEvent, Session } from "../lib/types";
import { useAgentRun } from "./useAgentRun";

let emit: (event: AgentEvent) => void = () => {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_name: string, callback: (event: { payload: AgentEvent }) => void) => {
    emit = (payload) => callback({ payload });
    return () => {};
  }),
}));
vi.mock("../lib/api", () => ({
  api: {
    sendMessage: vi.fn(async () => Promise.reject("message trop long")),
    getSession: vi.fn(async () => new Promise(() => {})),
  },
  errorMessage: String,
}));

test("a refused send reports false and shows a toast, not the run error box", async () => {
  const toast = vi.fn();
  const { result } = renderHook(() => useAgentRun(toast, () => {}));
  act(() => result.current.show({ id: "s1", messages: [] } as unknown as Session));
  let sent = true;
  await act(async () => {
    sent = await result.current.send("bonjour");
  });
  expect(sent).toBe(false);
  expect(toast).toHaveBeenCalledWith("error", "message trop long");
  expect(result.current.error).toBeNull();
  expect(result.current.running).toBe(false);
});

test("a run on another conversation keeps going, keeps its text and is marked until seen", async () => {
  const settled = vi.fn();
  const { result } = renderHook(() => useAgentRun(vi.fn(), settled));
  const other = { id: "b", messages: [] } as unknown as Session;
  act(() => result.current.show({ id: "a", messages: [] } as unknown as Session));
  await act(async () => {});
  act(() => {
    emit({ type: "run_started", session_id: "b", messages: [] } as unknown as AgentEvent);
    emit({ type: "delta", session_id: "b", kind: "content", text: "Bonjour" } as AgentEvent);
  });
  expect(result.current.runs.b).toEqual({ state: "running" });
  expect(result.current.running).toBe(false);
  expect(result.current.live.read("a")).toBeNull();

  act(() => result.current.show(other));
  expect(result.current.running).toBe(true);
  expect(result.current.live.read("b")?.content).toBe("Bonjour");

  act(() => result.current.show({ id: "a", messages: [] } as unknown as Session));
  act(() => emit({ type: "run_finished", session_id: "b" } as unknown as AgentEvent));
  expect(result.current.runs.b).toEqual({ state: "done" });
  expect(settled).toHaveBeenCalled();
  act(() => result.current.show(other));
  expect(result.current.runs.b).toBeUndefined();
});

test("a cancelled run is told by its flag, not by its text", async () => {
  const toast = vi.fn();
  const { result } = renderHook(() => useAgentRun(toast, () => {}));
  act(() => result.current.show({ id: "a", messages: [] } as unknown as Session));
  await act(async () => {});
  act(() => {
    emit({ type: "run_started", session_id: "a", messages: [] } as unknown as AgentEvent);
    emit({ type: "error", session_id: "a", message: "Arrêté.", cancelled: true } as AgentEvent);
  });
  expect(toast).toHaveBeenCalledWith("info", "Arrêté.");
  expect(result.current.error).toBeNull();

  act(() => {
    emit({ type: "run_started", session_id: "b", messages: [] } as unknown as AgentEvent);
    emit({ type: "error", session_id: "b", message: "Arrêté.", cancelled: true } as AgentEvent);
  });
  expect(result.current.runs.b).toBeUndefined();

  act(() => {
    emit({ type: "run_started", session_id: "a", messages: [] } as unknown as AgentEvent);
    emit({
      type: "error",
      session_id: "a",
      message: "Requête annulée par le serveur",
      cancelled: false,
    });
  });
  expect(result.current.error).toBe("Requête annulée par le serveur");
});

test("an error is still there after a look at another conversation", async () => {
  const { result } = renderHook(() => useAgentRun(vi.fn(), () => {}));
  const [a, b] = ["a", "b"].map((id) => ({ id, messages: [] }) as unknown as Session);
  const fail = () =>
    emit({ type: "error", session_id: "a", message: "Model injoignable", cancelled: false });
  act(() => result.current.show(a));
  await act(async () => {});
  act(fail);
  act(() => result.current.show(b));
  expect(result.current.error).toBeNull();
  act(() => result.current.show(a));
  expect(result.current.error).toBe("Model injoignable");

  // Dismissed, it does not come back.
  act(() => void result.current.dismissError());
  act(() => result.current.show(b));
  act(() => result.current.show(a));
  expect(result.current.error).toBeNull();

  // The next run clears it, even out of sight.
  act(fail);
  act(() => result.current.show(b));
  act(() => emit({ type: "run_started", session_id: "a", messages: [] } as unknown as AgentEvent));
  act(() => result.current.show(a));
  expect(result.current.error).toBeNull();
});

const failInBackground = async (thenFinish: boolean) => {
  const { result } = renderHook(() => useAgentRun(vi.fn(), () => {}));
  act(() => result.current.show({ id: "a", messages: [] } as unknown as Session));
  await act(async () => {});
  act(() => {
    emit({ type: "run_started", session_id: "b", messages: [] } as unknown as AgentEvent);
    emit({ type: "error", session_id: "b", message: "Réponse tronquée", cancelled: false });
    if (thenFinish) emit({ type: "run_finished", session_id: "b" } as unknown as AgentEvent);
  });
  return result;
};

test("a run that failed on another conversation stays failed after run_finished", async () => {
  const result = await failInBackground(true);
  expect(result.current.runs.b?.state).toBe("failed");
});

test("opening a conversation whose run failed in the background shows the error", async () => {
  const result = await failInBackground(false);
  act(() => result.current.show({ id: "b", messages: [] } as unknown as Session));
  expect(result.current.error).toBe("Réponse tronquée");
  expect(result.current.runs.b).toBeUndefined();
});
