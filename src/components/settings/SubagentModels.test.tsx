// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { ApiProbe, Config } from "../../lib/types";
import { SubagentModels } from "./SubagentModels";

vi.mock("../../lib/api", () => ({ api: {}, errorMessage: String }));
afterEach(cleanup);

const profile = (id: string, name: string, model: string) => ({
  id,
  name,
  base_url: `https://${id}.test/v1`,
  api_key: "",
  model,
  models: [],
  context_window: 64_000,
});
const list = (...models: string[]) =>
  ({ models, context_windows: {}, text_only: [], messages_only: [] }) as unknown as ApiProbe;

/** Two connections: a long list, and one that was not read. */
function page() {
  const saved = {} as { config: Config };
  function Stateful() {
    const [draft, setDraft] = useState({
      model: {
        provider: "api",
        active_profile: "a",
        profiles: [profile("a", "OpenCode", "glm-1"), profile("b", "Muet", "seul")],
      },
      server: { ctx: 8192 },
      agent: { subagents_enabled: true, subagent_models: [], custom_agents: [] },
    } as unknown as Config);
    saved.config = draft;
    const names = Array.from({ length: 40 }, (_, index) => `glm-${index + 1}`);
    return (
      <SubagentModels
        draft={draft}
        update={setDraft}
        expert={false}
        apiModels={{ a: list(...names, "grok-4") }}
      />
    );
  }
  render(<Stateful />);
  return saved;
}
const fold = (name: string) => screen.getByText(name).closest("details")!;
const search = (value: string) =>
  fireEvent.change(screen.getByRole("searchbox"), { target: { value } });

test("every model of a service is listed, and one whose list is missing says so", () => {
  page();
  const all = within(fold("OpenCode"));
  expect(all.getAllByRole("switch", { hidden: true })).toHaveLength(41);
  expect(fold("OpenCode").textContent).toContain("1 sur 41 pour les subagents");
  expect(fold("Muet").textContent).toContain("Ce service n'a pas donné sa liste");
});

test("each search opens its results, even in a group closed by hand", () => {
  page();
  expect(fold("OpenCode").open).toBe(false);
  search("grok");
  expect(fold("OpenCode").open).toBe(true);
  expect(fold("OpenCode").textContent).toContain("1 trouvés");
  fold("OpenCode").open = false;
  fireEvent(fold("OpenCode"), new Event("toggle"));
  search("glm");
  expect(fold("OpenCode").open).toBe(true);
  // Part of the name of the connection does not bring all of its models along.
  search("open grok");
  expect(screen.getAllByRole("switch", { name: /pour les subagents/ })).toHaveLength(1);
});

test("the allowed ones are shown alone, and one just removed stays to be put back", () => {
  const saved = page();
  fireEvent.click(screen.getByRole("radio", { name: "Autorisés" }));
  const only = () => within(fold("OpenCode")).getAllByRole<HTMLInputElement>("switch");
  expect(only()).toHaveLength(1);
  fireEvent.click(only()[0]);
  expect(only().map((item) => item.checked)).toEqual([false]);
  expect(saved.config.agent.subagent_models).toContainEqual({
    profile: "a",
    model: "glm-1",
    allowed: false,
  });
});
