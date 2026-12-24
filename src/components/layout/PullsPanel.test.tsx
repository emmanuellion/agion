// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import type { PullDetail } from "../../lib/types";
import { PullsPanel } from "./PullsPanel";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("../../lib/api", () => ({
  api: { listPulls: vi.fn(), readPull: vi.fn(), reviewPull: vi.fn(), createPull: vi.fn() },
  errorMessage: String,
}));

afterEach(cleanup);

const pull = {
  number: 7,
  title: "Corriger le menu",
  author: { login: "ana" },
  headRefName: "menu",
  baseRefName: "main",
  isDraft: false,
  url: "https://github.com/a/b/pull/7",
};
const detail: PullDetail = {
  ...pull,
  body: "",
  comments: [],
  reviews: [],
  statusCheckRollup: null,
  diff: "diff --git a/a.ts b/a.ts\n@@ -1,1 +1,2 @@\n un\n+deux\n",
  cut: false,
};

test("a note on a line goes to the agent, or to GitHub", async () => {
  vi.mocked(api.listPulls).mockResolvedValue({ pulls: [pull], branch: "main", base: "main" });
  vi.mocked(api.readPull).mockResolvedValue(detail);
  vi.mocked(api.reviewPull).mockResolvedValue(undefined);
  const onAnnotate = vi.fn();
  render(
    <PullsPanel sessionId="s" onClose={() => {}} onOpenPath={() => {}} onAnnotate={onAnnotate} />,
  );
  fireEvent.click(await screen.findByText("Corriger le menu"));

  const note = async (text: string) => {
    fireEvent.click(await screen.findByRole("button", { name: "Écrire une note sur la ligne 2" }));
    const field = document.querySelector<HTMLTextAreaElement>(".pull-view textarea")!;
    fireEvent.change(field, { target: { value: text } });
    fireEvent.submit(field.closest("form")!);
  };
  await note("à renommer");
  fireEvent.click(screen.getByRole("button", { name: "Envoyer à l'agent" }));
  expect(onAnnotate.mock.calls[0][0]).toContain("- a.ts, ligne 2 : à renommer");
  expect(api.reviewPull).not.toHaveBeenCalled();

  await note("encore");
  fireEvent.click(screen.getByRole("button", { name: "Publier sur GitHub" }));
  await waitFor(() => expect(api.reviewPull).toHaveBeenCalled());
  expect(vi.mocked(api.reviewPull).mock.calls[0]).toEqual([
    "s",
    7,
    "COMMENT",
    "",
    [{ path: "a.ts", line: 2, old: false, text: "encore" }],
  ]);
});

test("without gh, what to install is said", async () => {
  vi.mocked(api.listPulls).mockRejectedValue("Installe GitHub CLI");
  render(
    <PullsPanel sessionId="s" onClose={() => {}} onOpenPath={() => {}} onAnnotate={() => {}} />,
  );
  expect(await screen.findByText("Installe GitHub CLI")).toBeTruthy();
});
