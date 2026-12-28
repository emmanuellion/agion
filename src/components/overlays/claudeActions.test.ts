import { expect, test, vi } from "vitest";
import { claudeActions } from "./claudeActions";

test("the sessions of the folder on screen come first, each with its account", () => {
  const session = (id: string, folder: string, config_dir = "") => ({
    id,
    folder,
    config_dir,
    title: `Titre ${id}`,
    updated_at: new Date(2026, 2, 4).getTime(),
  });
  const found = [session("a", "/x"), session("b", "/ici", "/u/.claude-perso"), session("c", "/x")];
  const open = vi.fn();
  const actions = claudeActions(found, "/ici", open);
  expect(actions.map((action) => [action.group, action.label])).toEqual([
    ["/ici", "Titre b"],
    ["/x", "Titre a"],
    ["/x", "Titre c"],
  ]);
  expect(actions[0].hint).toBe("Claude Code perso, 4 mars");
  actions[0].run();
  expect(open).toHaveBeenCalledWith(found[1]);
});
