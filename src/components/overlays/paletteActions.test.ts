import { expect, test, vi } from "vitest";
import type { Config, Session, SessionSummary } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { paletteActions } from "./paletteActions";

const row = (id: string) => ({ id, title: `Titre ${id}` }) as SessionSummary;
function setup(change: Partial<Parameters<typeof paletteActions>[0]> = {}) {
  const options = {
    config: testConfig,
    session: { id: "a" } as Session,
    sessions: [row("a"), row("b")],
    currentId: "a",
    running: false,
    hasMessages: true,
    terminal: false,
    sidebarHidden: false,
    newChat: vi.fn(),
    resumeAgent: vi.fn(),
    compare: vi.fn(),
    applyConfig: vi.fn(),
    duplicate: vi.fn(),
    toggleWorktree: vi.fn(),
    undo: vi.fn(),
    openWorkspace: vi.fn(),
    toggleTerminal: vi.fn(),
    toggleSidebar: vi.fn(),
    showShortcuts: vi.fn(),
    setPanel: vi.fn(),
    setSettingsTab: vi.fn(),
    openServer: vi.fn(),
    selectSession: vi.fn(),
    ...(change as object),
  };
  const actions = paletteActions(options);
  const run = (id: string) => actions.find((action) => action.id === id)!.run();
  return { options, actions, ids: actions.map((action) => action.id), run };
}

test("every action does what it says", () => {
  const { options, run, ids } = setup();
  run("new");
  run("new-chat");
  expect(options.newChat.mock.calls).toEqual([[false], [true]]);
  for (const panel of ["files", "activity", "page", "history", "pulls"]) {
    run(panel);
    expect(options.setPanel).toHaveBeenLastCalledWith(panel);
  }
  for (const [id, called] of [
    ["agents", options.resumeAgent],
    ["duplicate", options.duplicate],
    ["worktree", options.toggleWorktree],
    ["undo", options.undo],
    ["workspace", options.openWorkspace],
    ["terminal", options.toggleTerminal],
    ["sidebar", options.toggleSidebar],
    ["server", options.openServer],
  ] as const) {
    run(id);
    expect(called, id).toHaveBeenCalledOnce();
  }
  run("settings");
  run("tools");
  expect(options.setSettingsTab.mock.calls).toEqual([["models"], ["tools"]]);
  run("session-b");
  expect(options.selectSession).toHaveBeenCalledWith("b");
  expect(ids).not.toContain("session-a");
  expect(new Set(ids).size).toBe(ids.length);
});

test("plan mode and the theme change the settings", () => {
  const { options, run } = setup();
  const changed = () =>
    (options.applyConfig.mock.lastCall![0] as (c: Config) => Config)(testConfig);
  run("plan");
  expect(changed().agent.plan_mode).toBe(true);
  run("theme-dark");
  expect(changed().ui.theme).toBe("dark");
});

test("a run, a free talk and an empty window hide what they cannot do", () => {
  const busy = setup({ running: true }).ids;
  for (const id of ["plan", "duplicate", "worktree"]) expect(busy).not.toContain(id);
  const talk = setup({ session: { id: "a", chat: true } as Session }).ids;
  for (const id of ["worktree", "workspace", "pulls"]) expect(talk).not.toContain(id);
  const none = setup({ session: null, currentId: null }).ids;
  for (const id of ["duplicate", "worktree", "terminal"]) expect(none).not.toContain(id);
});
