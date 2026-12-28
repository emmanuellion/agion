import { expect, test, vi } from "vitest";
import type { Program } from "../../lib/models";
import { agentActions } from "./agentActions";

test("the sessions of the folder on screen come first, each with its account", () => {
  const session = (
    id: string,
    folder: string,
    config_dir = "",
    program: Program = "claude-code",
  ) => ({
    program,
    id,
    folder,
    config_dir,
    title: `Titre ${id}`,
    updated_at: new Date(2026, 2, 4).getTime(),
  });
  const found = [
    session("a", "/x"),
    session("b", "/ici", "/u/.claude-perso"),
    session("c", "/x", "", "codex"),
  ];
  const open = vi.fn();
  const actions = agentActions(found, "/ici", open);
  expect(actions.map((action) => [action.group, action.label])).toEqual([
    ["/ici", "Titre b"],
    ["/x", "Titre a"],
    ["/x", "Titre c"],
  ]);
  expect(actions[0].hint).toBe("Claude Code perso, 4 mars");
  expect(actions[2].hint).toBe("Codex, 4 mars");
  actions[0].run();
  expect(open).toHaveBeenCalledWith(found[1]);
});
