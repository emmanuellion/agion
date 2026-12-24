// @vitest-environment jsdom
import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import type { Config } from "../lib/types";
import { api } from "../lib/api";
import { BLANK } from "../lib/services";
import { testConfig } from "../lib/testConfig";
import { useCommands } from "./useCommands";

vi.mock("../lib/api", () => ({ api: { getSessionCost: vi.fn(async () => null) } }));

const config: Config = {
  ...testConfig,
  model: {
    provider: "api",
    active_profile: "p",
    profiles: [
      { ...BLANK, id: "p", name: "Test", base_url: "https://x.fr/v1", model: "petit-modele" },
      { ...BLANK, id: "q", name: "Autre", base_url: "https://y.fr/v1", model: "grand-modele" },
    ],
  },
};

function setup({ running = false, goal = "" } = {}) {
  const view = {
    running,
    session: {
      goal,
      messages: [{ role: "user" }, { role: "assistant" }, { role: "user" }],
      usage: { prompt_tokens: 100, completion_tokens: 20, total_tokens: 120, cached_tokens: 75 },
    },
    compact: vi.fn(async () => ({ summarized_messages: 4, before: 9000, after: 1000 })),
  };
  const spies = {
    toast: vi.fn(),
    selectModel: vi.fn(async () => true),
    keepModel: vi.fn(async () => true),
    showHelp: vi.fn(),
  };
  const { result } = renderHook(() =>
    useCommands({
      config,
      run: { view: () => view } as never,
      models: [],
      apiModels: {},
      settingsOf: (own) => own,
      ...spies,
    }),
  );
  return { command: result.current, view, ...spies };
}

beforeEach(() => vi.clearAllMocks());

test("a message or a skill is not a command", () => {
  const { command } = setup();
  for (const text of ["bonjour", "/blender fais un cube", "/goal finir le site"]) {
    expect(command("a", text), text).toBe(false);
  }
});

test("/help and /goal answer at once", () => {
  const { command, showHelp } = setup();
  expect(command("a", "/help")).toBe(true);
  expect(showHelp).toHaveBeenCalledOnce();
  const other = setup({ goal: "finir le site" });
  expect(other.command("a", "/goal")).toBe(true);
  expect(other.toast).toHaveBeenCalledWith("info", "Objectif : finir le site");
});

test("/stats says what the conversation consumed", async () => {
  const { command, toast } = setup();
  command("a", "/stats");
  await waitFor(() => expect(toast).toHaveBeenCalled());
  expect(api.getSessionCost).toHaveBeenCalledWith("a");
  expect(toast.mock.calls[0][1]).toMatch(/2 messages.*75 en cache, 75 %.*20 sortie/);
});

test("/compact keeps the focus given, and waits for the end of a run", async () => {
  const { command, view, toast } = setup();
  command("a", "/compact garde les chemins");
  await waitFor(() => expect(toast).toHaveBeenCalledWith("success", expect.any(String)));
  expect(view.compact).toHaveBeenCalledWith(config.model, "garde les chemins");
  const busy = setup({ running: true });
  busy.command("a", "/compact");
  await waitFor(() => expect(busy.toast).toHaveBeenCalledWith("error", expect.any(String)));
  expect(busy.view.compact).not.toHaveBeenCalled();
});

test("/model finds a model by a part of its name", async () => {
  const { command, selectModel, toast } = setup();
  command("a", "/model grand");
  await waitFor(() =>
    expect(selectModel).toHaveBeenCalledWith(
      "a",
      expect.objectContaining({ model: "grand-modele" }),
    ),
  );
  command("a", "/model inconnu");
  await waitFor(() =>
    expect(toast).toHaveBeenCalledWith("error", "Aucun model ne correspond à « inconnu »."),
  );
  expect(selectModel).toHaveBeenCalledOnce();
});

test("/effort changes this conversation only", async () => {
  const { command, keepModel } = setup();
  command("a", "/effort high");
  await waitFor(() => expect(keepModel).toHaveBeenCalledOnce());
  const [id, next] = keepModel.mock.calls[0] as unknown as [string, Config];
  expect([id, next.agent.reasoning_effort]).toEqual(["a", "high"]);
  expect(config.agent.reasoning_effort).toBe("medium");
});
