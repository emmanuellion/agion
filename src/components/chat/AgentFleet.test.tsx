// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { SubAgent } from "../../lib/agents";
import type { Message } from "../../lib/types";
import { createLiveFeed } from "../../lib/liveFeed";
import { Thread } from "./Thread";

beforeEach(() =>
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  ),
);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const now = Date.now();
const working = (id: string, task: string): SubAgent => ({
  id,
  task,
  model: null,
  effort: null,
  state: "working",
  startedAt: now,
  endedAt: null,
  steps: [{ id: "1", summary: `Lire ${id}`, risk: "read", at: now, duration: null, failed: false }],
  tokens: null,
  usage: null,
  text: "",
  reasoning: "",
  answer: "",
});
const thread = (messages: Message[], agents: SubAgent[]) => (
  <Thread
    sessionId="s"
    messages={messages}
    live={createLiveFeed()}
    agents={agents}
    running
    activity="Déléguer"
    error={null}
    empty={null}
    onOpenPath={() => {}}
    onRegenerate={() => {}}
    onDismissError={() => {}}
  />
);
const request = { id: "u", role: "user", content: "Cherche", created_at: now } as Message;
const result = {
  id: "t",
  role: "tool",
  tool_call_id: "a",
  created_at: now,
  content: JSON.stringify({ ok: true, result: { answer: "Trouvé dans a" } }),
  meta: { tool: "delegate", args: { task: "Un" }, duration_ms: 10 },
} as Message;

test("sub-agents show together, and an open one stays open when its result comes in", () => {
  const { rerender } = render(thread([request], [working("a", "Un"), working("b", "Deux")]));
  expect(screen.getByText("2 agents au travail")).toBeTruthy();
  expect(screen.getByText("Lire a")).toBeTruthy();
  expect(screen.getByText("Lire b")).toBeTruthy();
  // They say it themselves.
  expect(screen.queryByText("Déléguer")).toBeNull();

  const lane = () => screen.getByRole("button", { name: /Un/ });
  fireEvent.click(lane());
  rerender(thread([request, result], [working("b", "Deux")]));
  expect(screen.getByText("1 agent au travail")).toBeTruthy();
  expect(screen.getByText("1 fini sur 2")).toBeTruthy();
  expect(lane().getAttribute("aria-expanded")).toBe("true");
  expect(screen.getAllByText("Trouvé dans a")).toHaveLength(2);
  expect(screen.getAllByRole("region", { name: "Subagents" })).toHaveLength(1);
});
