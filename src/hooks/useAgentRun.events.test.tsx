// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { AgentEvent, Message, Session } from "../lib/types";
import { api } from "../lib/api";
import { useAgentRun } from "./useAgentRun";

let emit: (event: AgentEvent) => void = () => {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_name: string, callback: (event: { payload: AgentEvent }) => void) => {
    emit = (payload) => callback({ payload });
    return () => {};
  }),
}));
vi.mock("../lib/api", () => ({
  api: { getSession: vi.fn(), sendMessage: vi.fn(), withdrawMessage: vi.fn() },
  errorMessage: String,
}));

const message = (id: string, role: string, content = "") =>
  ({ id, role, content }) as unknown as Message;
const event = (fields: Record<string, unknown>) =>
  ({ session_id: "a", ...fields }) as unknown as AgentEvent;

/** The hook with conversation "a" on screen, and its subscription in place. */
async function shown() {
  const toast = vi.fn();
  const hook = renderHook(() => useAgentRun(toast, () => {}));
  act(() =>
    hook.result.current.show({
      id: "a",
      messages: [message("m1", "user", "Bonjour")],
    } as unknown as Session),
  );
  await act(async () => {});
  return { toast, result: hook.result };
}

beforeEach(() => {
  // Never answers: the refresh after a run is tested on its own.
  vi.mocked(api.getSession).mockReturnValue(new Promise(() => {}));
});

test("progress and activity follow the steps and the tools of the run", async () => {
  const { result } = await shown();
  act(() => emit(event({ type: "run_started", messages: [message("m1", "user", "Bonjour")] })));
  expect(result.current.running).toBe(true);

  act(() => emit(event({ type: "step", step: 2, max_steps: 40 })));
  expect(result.current.progress).toEqual({ step: 2, maxSteps: 40 });
  act(() => emit(event({ type: "delta", kind: "tool_call", text: "read_file" })));
  expect(result.current.activity).toBe("Prépare l'appel read_file");
  act(() => emit(event({ type: "tool_started", summary: "Lire notes.txt" })));
  expect(result.current.activity).toBe("Lire notes.txt");
  // The result of the tool is in: nothing is in progress until the next event.
  act(() => emit(event({ type: "message", message: message("t1", "tool", "contenu") })));
  expect(result.current.activity).toBeNull();
  act(() => emit(event({ type: "activity", text: "Résume la conversation" })));
  expect(result.current.activity).toBe("Résume la conversation");
});

test("a message received twice is listed once, as it was last told", async () => {
  const { result } = await shown();
  const answer = message("m2", "assistant", "Salut");
  act(() => {
    emit(event({ type: "message", message: answer }));
    emit(event({ type: "message", message: { ...answer, meta: { proofs: [] } } }));
  });
  expect(result.current.messages.map((item) => item.id)).toEqual(["m1", "m2"]);
  expect(result.current.messages[1].meta).toEqual({ proofs: [] });
});

test("the context gauge follows the run, and its warnings reach the user", async () => {
  const { result, toast } = await shown();
  act(() => emit(event({ type: "context", tokens: 1200, budget: 64000 })));
  expect(result.current.context).toEqual({ tokens: 1200, budget: 64000 });

  act(() =>
    emit(event({ type: "context_compacted", summarized_messages: 12, tokens: 900, budget: 64000 })),
  );
  expect(result.current.context).toEqual({ tokens: 900, budget: 64000 });
  expect(toast).toHaveBeenCalledWith("info", "Context compacté : 12 messages résumés.");

  act(() => emit(event({ type: "context_trimmed", dropped: 3 })));
  expect(toast).toHaveBeenCalledWith("warning", expect.stringContaining("3 anciens messages"));
  act(() => emit(event({ type: "warning", message: "tool lent" })));
  expect(toast).toHaveBeenCalledWith("error", "tool lent");
});

test("an answer that starts again forgets what was shown", async () => {
  const { result } = await shown();
  const frame = () => act(() => new Promise<void>((done) => requestAnimationFrame(() => done())));
  act(() => emit(event({ type: "delta", kind: "content", text: "Je comm" })));
  await frame();
  expect(result.current.live.read("a")?.content).toBe("Je comm");

  act(() => emit(event({ type: "restarted" })));
  expect(result.current.live.read("a")).toBeNull();
  act(() => emit(event({ type: "delta", kind: "content", text: "Je commence" })));
  await frame();
  expect(result.current.live.read("a")?.content).toBe("Je commence");
});

test("the end of a run clears its progress, keeps its speeds and reloads the conversation", async () => {
  const { result } = await shown();
  const stored = { id: "a", messages: [message("m1", "user"), message("m2", "assistant", "Fait")] };
  vi.mocked(api.getSession).mockResolvedValue(stored as unknown as Session);
  act(() => {
    emit(event({ type: "run_started", messages: [message("m1", "user")] }));
    emit(event({ type: "step", step: 1, max_steps: 40 }));
    emit(event({ type: "activity", text: "Écrit" }));
  });
  await act(async () =>
    emit(
      event({
        type: "run_finished",
        tokens_per_second: 42,
        prefill_tokens_per_second: 300,
        prefill_estimated: true,
      }),
    ),
  );
  expect(result.current.running).toBe(false);
  expect(result.current.progress).toBeNull();
  expect(result.current.activity).toBeNull();
  expect(result.current.speed).toEqual({ prefill: 300, decode: 42, estimated: true });
  // The stored conversation replaces what the events built.
  expect(result.current.messages.map((item) => item.id)).toEqual(["m1", "m2"]);
  expect(result.current.session?.id).toBe("a");
});

test("an error stops the run and is shown, a cancellation is only told", async () => {
  const { result, toast } = await shown();
  act(() => {
    emit(event({ type: "run_started", messages: [] }));
    emit(event({ type: "step", step: 3, max_steps: 40 }));
    emit(event({ type: "error", message: "clé refusée", cancelled: false }));
  });
  expect(result.current.error).toBe("clé refusée");
  expect(result.current.running).toBe(false);
  expect(result.current.progress).toBeNull();

  act(() => {
    result.current.dismissError();
    emit(event({ type: "run_started", messages: [] }));
    emit(event({ type: "error", message: "Arrêté", cancelled: true }));
  });
  expect(result.current.error).toBeNull();
  expect(toast).toHaveBeenCalledWith("info", "Arrêté");
});

test("what happens in another conversation leaves the one on screen alone", async () => {
  const { result, toast } = await shown();
  act(() => {
    emit(event({ type: "step", session_id: "b", step: 5, max_steps: 40 }));
    emit(event({ type: "activity", session_id: "b", text: "Ailleurs" }));
    emit(event({ type: "context", session_id: "b", tokens: 9, budget: 10 }));
    emit(event({ type: "message", session_id: "b", message: message("x", "assistant") }));
    emit(event({ type: "warning", session_id: "b", message: "ailleurs" }));
  });
  expect(result.current.progress).toBeNull();
  expect(result.current.activity).toBeNull();
  expect(result.current.context).toBeNull();
  expect(result.current.messages.map((item) => item.id)).toEqual(["m1"]);
  expect(toast).not.toHaveBeenCalled();
});

test("a message sent during the run waits until the run takes it", async () => {
  const { result } = await shown();
  act(() => emit(event({ type: "run_started", messages: [message("m1", "user", "Bonjour")] })));
  // The backend says it queued the message: the conversation was generating.
  vi.mocked(api.sendMessage).mockResolvedValue("m2");
  let sent = false;
  await act(async () => {
    sent = await result.current.send("Et trie par date");
  });
  expect(sent).toBe(true);
  expect(api.sendMessage).toHaveBeenCalledWith("a", "Et trie par date", [], []);
  expect(result.current.queued).toEqual([
    { id: "m2", text: "Et trie par date", attachments: [], quotes: [] },
  ]);
  expect(result.current.running).toBe(true);

  // A word from another conversation is not the one that waits.
  act(() =>
    emit(
      event({
        type: "message",
        message: message("p1", "user", "(Agion) Message de la conversation « B »"),
      }),
    ),
  );
  expect(result.current.queued).toHaveLength(1);

  // The run takes it at its next step: it joins the thread and stops waiting.
  act(() => emit(event({ type: "message", message: message("m2", "user", "Et trie par date") })));
  expect(result.current.queued).toEqual([]);
  expect(result.current.messages.map((item) => item.id)).toEqual(["m1", "p1", "m2"]);
});

test("a message the run never took is still there when the run ends, to be given back", async () => {
  const { result } = await shown();
  act(() => emit(event({ type: "run_started", messages: [] })));
  vi.mocked(api.sendMessage).mockResolvedValue("m9");
  await act(async () => {
    await result.current.send("Trop tard");
  });
  act(() => emit(event({ type: "error", message: "Arrêté", cancelled: true })));
  expect(result.current.running).toBe(false);
  expect(result.current.queued).toEqual([
    { id: "m9", text: "Trop tard", attachments: [], quotes: [] },
  ]);
  // Taken back too late, it stays; in time, it goes.
  vi.mocked(api.withdrawMessage).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await act(async () => expect(await result.current.withdraw("m9")).toBe(false));
  expect(result.current.queued).toHaveLength(1);
  await act(async () => expect(await result.current.withdraw("m9")).toBe(true));
  expect(result.current.queued).toEqual([]);
  act(() => result.current.dropQueued("a"));
  expect(result.current.queued).toEqual([]);
});

test("the goal follows the run, and its end is said", async () => {
  const { toast, result } = await shown();
  act(() => emit(event({ type: "goal", goal: "les tests passent" })));
  expect(result.current.session?.goal).toBe("les tests passent");
  expect(toast).not.toHaveBeenCalled();
  act(() => emit(event({ type: "goal", goal: null })));
  expect(result.current.session?.goal).toBeNull();
  expect(toast).toHaveBeenCalledWith("success", "Objectif atteint.");
});
