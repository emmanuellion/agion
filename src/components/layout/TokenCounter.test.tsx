// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { Message } from "../../lib/types";
import { TokenCounter } from "./TokenCounter";

const api = vi.hoisted(() => ({ getSessionCost: vi.fn() }));
vi.mock("../../lib/api", () => ({ api }));
afterEach(cleanup);

test("the counter shows the tokens, then the share of each model on a click", async () => {
  api.getSessionCost.mockResolvedValue({
    models: [
      { model: "claude", requests: 1, input: 100, cached: 700, output: 50 },
      { model: "flash", requests: 3, input: 100, cached: 100, output: 150 },
    ],
    amounts: [{ currency: "USD", amount: 0.5 }],
    unpriced: [],
    counted: true,
  });
  render(
    <TokenCounter sessionId="a" usage={undefined} revision={1} messages={[]} context={null} />,
  );
  const counter = await screen.findByRole("button", {
    // The number and its unit are held by a no-break space.
    name: /1\sk envoyés, 200 écrits, 80 % lus en cache/,
  });
  fireEvent.click(counter);
  const detail = within(screen.getByRole("dialog"));
  expect(detail.getByText("4")).toBeTruthy();
  expect(detail.getAllByRole("rowheader").map((cell) => cell.textContent)).toEqual([
    "claude",
    "flash",
  ]);
});

test("nothing shows before the first token", () => {
  api.getSessionCost.mockResolvedValue({ models: [], amounts: [], unpriced: [], counted: false });
  const { container } = render(
    <TokenCounter sessionId="a" usage={undefined} revision={1} messages={[]} context={null} />,
  );
  expect(container.textContent).toBe("");
});

test("sub-agents and tools are listed from the most to the least costly", async () => {
  api.getSessionCost.mockResolvedValue({ models: [], amounts: [], unpriced: [], counted: false });
  let id = 0;
  const result = (name: string, content: string, meta: Message["meta"]): Message => ({
    id: String(++id),
    role: "tool",
    name,
    content,
    created_at: 0,
    meta,
  });
  const mission = (task: string, prompt: number, cached: number, completion: number) =>
    result("delegate", "{}", {
      args: { task },
      agent: {
        steps: [],
        usage: {
          prompt_tokens: prompt,
          cached_tokens: cached,
          completion_tokens: completion,
          cache_write_tokens: 0,
        },
      },
    });
  render(
    <TokenCounter
      sessionId="a"
      usage={{ prompt_tokens: 10, completion_tokens: 5, total_tokens: 15 }}
      revision={1}
      context={null}
      messages={[
        // More tokens, yet cheaper: nearly all of them were in the cache.
        mission("Relire", 900, 900, 10),
        mission("Écrire", 500, 0, 100),
        result("read_file", "x".repeat(300), { args: { path: "a" } }),
        result("read_file", "x".repeat(3000), { args: { path: "b" } }),
      ]}
    />,
  );
  fireEvent.click(await screen.findByRole("button", { name: /Tokens de la conversation/ }));
  const [agents, tools] = screen.getAllByRole("table");
  const rows = (table: HTMLElement) =>
    within(table)
      .getAllByRole("row")
      .slice(1)
      .map((row) => [...row.children].map((cell) => cell.textContent));
  expect(rows(agents)).toEqual([
    ["Écrire", "500", "0", "100"],
    ["Relire", "900", "900", "10"],
    ["2 subagents", expect.stringMatching(/^1,4\sk$/), "900", "110"],
  ]);
  expect(rows(tools).map((row) => row.slice(0, 2))).toEqual([
    ["read_file", "2"],
    ["delegate", "2"],
  ]);
  expect(rows(tools)[0][3]).toMatch(/^1,1\sk$/);
});
