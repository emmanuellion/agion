import { expect, test } from "vitest";
import type { AgentEvent, Message } from "./types";
import { agentOf, follow, inBackground, type SubAgent } from "./agents";

const event = (fields: Record<string, unknown>) =>
  ({ session_id: "s", ...fields }) as unknown as AgentEvent;
const inside = (call_id: string, fields: Record<string, unknown>) =>
  event({ type: "sub_agent", call_id, event: event(fields) });
const start = (call_id: string, task: string) =>
  event({ type: "tool_started", call_id, name: "delegate", args: { task } });

test("each event reaches its own agent, until its result joins the conversation", () => {
  let agents: SubAgent[] = [];
  const play = (at: number, ...events: AgentEvent[]) => {
    for (const item of events) agents = follow(agents, item, at);
  };
  play(100, start("a", "Un"), start("b", "Deux"));
  expect(agents.map((agent) => agent.state)).toEqual(["queued", "queued"]);

  play(200, inside("a", { type: "delta", kind: "content", text: "Je cherche" }));
  play(300, inside("a", { type: "tool_started", call_id: "1", summary: "Lire x", risk: "read" }));
  expect(agents[0]).toMatchObject({ state: "working", startedAt: 200, text: "Je cherche" });
  expect(agents[0].steps[0]).toMatchObject({ at: 300, duration: null });
  expect(agents[1].state).toBe("queued");

  play(400, inside("a", { type: "tool_finished", call_id: "1", ok: false, duration_ms: 90 }));
  play(450, inside("a", { type: "tool_finished", call_id: "2", ok: false, duration_ms: 0 }));
  expect(agents[0].steps).toMatchObject([
    { duration: 90, failed: true },
    { duration: 0, failed: true },
  ]);
  play(500, inside("a", { type: "step", step: 2, max_steps: 30 }));
  expect(agents[0].text).toBe("");
  play(600, event({ type: "sub_agent_ended", call_id: "a", ok: true, answer: "Trouvé" }));
  expect(agents[0]).toMatchObject({ state: "done", endedAt: 600, answer: "Trouvé" });

  play(700, event({ type: "message", message: { role: "tool", tool_call_id: "a" } }));
  expect(agents.map((agent) => agent.id)).toEqual(["b"]);
  // What does not concern it leaves the list as it is: nothing is drawn again.
  expect(follow(agents, event({ type: "tool_started", name: "read_file" }))).toBe(agents);
  play(800, event({ type: "error", message: "Arrêté", cancelled: true }));
  expect(agents).toEqual([]);
});

test("a stored result gives its agent back, with or without what it did", () => {
  const message = (content: string, meta: object) =>
    ({ id: "m", role: "tool", tool_call_id: "a", created_at: 9000, content, meta }) as Message;
  const args = { task: "Compte" };
  const step = { summary: "Lire x", risk: "read", at: 2000, duration_ms: 50, is_error: false };
  const full = agentOf(
    message(JSON.stringify({ ok: true, result: { answer: "42" } }), {
      args,
      duration_ms: 3000,
      agent: { started_at: 1000, tokens: 12, steps: [step] },
    }),
  );
  expect(full).toMatchObject({ task: "Compte", state: "done", answer: "42", tokens: 12 });
  expect([full.startedAt, full.endedAt, full.steps[0].duration]).toEqual([1000, 4000, 50]);

  const old = agentOf(message('{"ok":false,"error":"refusé"}', { args, is_error: true }));
  expect(old).toMatchObject({ state: "failed", answer: "refusé", steps: [] });
});

test("one in the background stays in view until its result is written on its call", () => {
  const stored = (meta: object, content = '{"ok":true,"result":{"background":true}}') =>
    ({
      id: "m",
      role: "tool",
      tool_call_id: "a",
      created_at: 9000,
      content,
      meta: { tool: "delegate", args: { task: "Compte" }, ...meta },
    }) as Message;
  let agents = follow([], start("a", "Compte"), 100);
  agents = follow(agents, event({ type: "message", message: stored({}) }), 200);
  expect(agents.map((agent) => agent.id)).toEqual(["a"]);
  expect(inBackground(stored({}, '{"ok":true,"result":{"answer":"42"}}'))).toBe(false);

  const done = { started_at: 1000, ended_at: 5000, steps: [], answer: "42" };
  expect(agentOf(stored({ agent: done }))).toMatchObject({
    state: "done",
    answer: "42",
    endedAt: 5000,
  });
  const failed = { ended_at: 5000, steps: [], error: "refusé" };
  expect(agentOf(stored({ agent: failed }))).toMatchObject({ state: "failed", answer: "refusé" });
  // Agion was closed before it ended.
  expect(agentOf(stored({}))).toMatchObject({ state: "failed", answer: "Arrêté avant la fin" });
});
