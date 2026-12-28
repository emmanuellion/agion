// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Comparison, Config, SessionModel } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { api } from "../../lib/api";
import { CompareForm, ComparisonDialog } from "./Compare";

const model = (name: string) => ({ profile: "p", model: name }) as SessionModel;
const entry = (id: string, change: Partial<Comparison["entries"][number]> = {}) => ({
  session_id: id,
  choice: model(id),
  running: false,
  answer: `Réponse de ${id}`,
  duration_ms: 4000,
  cost: { models: [], amounts: [], unpriced: [], counted: false },
  diff: null,
  cut: false,
  error: null,
  ...change,
});
const config = {
  ...testConfig,
  model: {
    ...testConfig.model,
    provider: "api",
    active_profile: "p",
    profiles: [
      {
        ...testConfig.model.profiles[0],
        id: "p",
        name: "Service",
        model: "petit",
        models: [{ name: "grand" }],
      },
    ],
  },
} as Config;

beforeEach(() => {
  vi.spyOn(api, "canCompareChanges").mockResolvedValue(true);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("sends the same request to the models picked, each in its copy when asked", async () => {
  const start = vi.spyOn(api, "startComparison").mockResolvedValue({ id: "c", errors: [] });
  const onStarted = vi.fn();
  render(
    <CompareForm
      sessionId="s"
      initialPrompt="Traduis la page"
      config={config}
      apiModels={{}}
      localModels={[]}
      onStarted={onStarted}
      onClose={() => {}}
    />,
  );
  const go = screen.getByText("Lancer la comparaison") as HTMLButtonElement;
  expect(go.disabled).toBe(true);
  const second = within(screen.getByLabelText("Model 2")).getByRole("combobox");
  fireEvent.change(second, { target: { value: "p petit" } });
  expect(screen.getByText("Le même model est choisi deux fois.")).toBeTruthy();
  fireEvent.change(second, { target: { value: "p grand" } });
  await waitFor(() =>
    expect((screen.getByRole("switch") as HTMLInputElement).disabled).toBe(false),
  );
  fireEvent.click(screen.getByRole("switch"));
  fireEvent.click(go);
  await waitFor(() => expect(onStarted).toHaveBeenCalledWith("c", []));
  const [session, prompt, models, write] = start.mock.calls[0];
  expect([session, prompt, models.map((item) => item.model), write]).toEqual([
    "s",
    "Traduis la page",
    ["petit", "grand"],
    true,
  ]);
});

test("nothing can be kept while a model still works", async () => {
  const read = vi.spyOn(api, "getComparison").mockResolvedValue({
    prompt: "Traduis",
    copies: true,
    entries: [entry("a"), entry("b", { running: true, answer: "" })],
  });
  const props = { runs: {}, onOpenSession: vi.fn(), onOpenPath: vi.fn(), onClose: vi.fn() };
  const onEnd = vi.fn();
  const { unmount } = render(<ComparisonDialog id="c" {...props} onEnd={onEnd} />);
  const keep = (await screen.findByText("Garder ces changements")) as HTMLButtonElement;
  expect(keep.disabled).toBe(true);
  expect(screen.getByText("Travaille")).toBeTruthy();
  unmount();

  const diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-un\n+deux";
  const done = { prompt: "Traduis", copies: true, entries: [entry("a", { diff }), entry("b")] };
  read.mockResolvedValue(done);
  render(<ComparisonDialog id="c" {...props} onEnd={onEnd} />);
  const first = within(await screen.findByLabelText("a"));
  expect(first.getByText("1 fichier, +1 −1")).toBeTruthy();
  fireEvent.click(first.getByText("Garder ces changements"));
  expect(onEnd).toHaveBeenCalledWith(done, "a");
});
