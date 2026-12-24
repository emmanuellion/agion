// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ModelCandidate, ProjectConfig, ServerStatus } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { Onboarding } from "./Onboarding";
import { ProjectDialog } from "./ProjectDialog";
import { ServerPanel } from "./ServerPanel";

const calls: string[] = [];
let backend: Record<string, () => unknown> = {};
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (name: string) => {
    calls.push(name);
    return backend[name]?.();
  }),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn() }));

beforeEach(() => {
  calls.length = 0;
  backend = {};
});
afterEach(cleanup);
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

test("the first launch takes the model found, and says what went wrong", async () => {
  const onComplete = vi.fn(async () => {
    throw "modèle illisible";
  });
  const onUseApi = vi.fn();
  render(
    <Onboarding
      config={testConfig}
      models={[{ path: "/m/a.gguf", name: "a", size: 1, source: "Bureau" } as ModelCandidate]}
      onComplete={onComplete}
      onRefreshModels={vi.fn()}
      onDismiss={vi.fn()}
      onUseApi={onUseApi}
    />,
  );
  click("utiliser une API à la place");
  expect(onUseApi).toHaveBeenCalledOnce();
  const buttons = screen.getAllByRole("button");
  fireEvent.click(buttons.find((button) => button.className.includes("button--primary"))!);
  await screen.findByText("modèle illisible");
  expect(onComplete).toHaveBeenCalledWith("/m/a.gguf", "/ws");
});

test("the local server starts, or stops, from its panel", async () => {
  backend.server_logs = () => "llama prêt";
  const panel = (state: string, error: string | null = null) => (
    <ServerPanel
      status={{ state, port: 18080, error, log_path: null } as ServerStatus}
      config={{ ...testConfig, model_path: "/m/a.gguf" }}
      onClose={vi.fn()}
      onOpenSettings={vi.fn()}
    />
  );
  const { rerender } = render(panel("running"));
  await screen.findByText("llama prêt");
  click("Arrêter");
  await waitFor(() => expect(calls).toContain("server_stop"));
  rerender(panel("error", "mémoire insuffisante"));
  expect(screen.getByRole("alert").textContent).toContain("mémoire insuffisante");
  await waitFor(() =>
    expect((screen.getByRole("button", { name: "Démarrer" }) as HTMLButtonElement).disabled).toBe(
      false,
    ),
  );
  click("Démarrer");
  await waitFor(() => expect(calls).toContain("server_start"));
});

test("a project is saved without stray spaces, and a refusal keeps it open", async () => {
  const onSave = vi.fn(async (_: ProjectConfig) => {});
  const onClose = vi.fn();
  render(
    <ProjectDialog
      project={{ name: "Site", instructions: "", workspace: "" } as ProjectConfig}
      defaultWorkspace="/ws"
      onSave={onSave}
      onDissolve={vi.fn()}
      onClose={onClose}
    />,
  );
  fireEvent.change(screen.getByLabelText("Nom"), { target: { value: " Boutique " } });
  onSave.mockRejectedValueOnce("ce nom est pris");
  click(/Enregistrer/);
  await screen.findByText("ce nom est pris");
  expect(onClose).not.toHaveBeenCalled();
  click(/Enregistrer/);
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(onSave.mock.lastCall![0].name).toBe("Boutique");
});
