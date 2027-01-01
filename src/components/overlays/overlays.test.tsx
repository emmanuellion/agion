// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { ApiProfile, ModelCandidate, ProjectConfig, ServerStatus } from "../../lib/types";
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
vi.mock("@tauri-apps/plugin-opener", () => ({ revealItemInDir: vi.fn(), openUrl: vi.fn() }));
let progress: (bytes: number) => void = () => {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (_: string, heard: (event: { payload: number }) => void) => {
    progress = (payload) => heard({ payload });
    return () => {};
  }),
}));

beforeEach(() => {
  calls.length = 0;
  backend = {};
});
afterEach(cleanup);
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

function onboarding(over: Partial<Parameters<typeof Onboarding>[0]> = {}) {
  const props = {
    config: testConfig,
    models: [] as ModelCandidate[],
    onUseFile: vi.fn(async () => {}),
    onUseProfile: vi.fn(async (_: ApiProfile, __: string) => {}),
    onDismiss: vi.fn(),
    onUseApi: vi.fn(),
    ...over,
  };
  return { props, ...render(<Onboarding {...props} />) };
}

test("the first launch offers the agent already signed in", async () => {
  backend.agent_accounts = () => [
    {
      program: "codex",
      accounts: [{ config_dir: "", account: "Compte ChatGPT", signed_in: true }],
    },
    { program: "claude-code", accounts: [] },
  ];
  backend.test_api_connection = () => ({
    models: ["gpt-5"],
    context_windows: {},
    text_only: [],
    messages_only: [],
  });
  const onUseProfile = vi.fn(async (_: ApiProfile, __: string) => {});
  onboarding({
    onUseProfile,
    models: [{ path: "/m/a.gguf", name: "a", size: 1, source: "Bureau" } as ModelCandidate],
  });
  await screen.findByRole("radio", { name: /Codex/ });
  click(/^Utiliser Codex/);
  await waitFor(() => expect(onUseProfile).toHaveBeenCalledOnce());
  const [profile, workspace] = onUseProfile.mock.lastCall!;
  expect(profile).toMatchObject({ base_url: "codex:", model: "gpt-5" });
  expect(workspace).toBe("/ws");
});

test("the first launch takes the model found, and says what went wrong", async () => {
  const onUseFile = vi.fn(async () => {
    throw "modèle illisible";
  });
  onboarding({
    models: [{ path: "/m/a.gguf", name: "a", size: 1, source: "Bureau" } as ModelCandidate],
    onUseFile,
  });
  click("Démarrer ce model");
  await screen.findByText("modèle illisible");
  expect(onUseFile).toHaveBeenCalledWith("/m/a.gguf", "/ws");
});

test("the first launch checks a key, then uses its model", async () => {
  backend.test_api_connection = () => ({
    models: ["m1", "m2"],
    context_windows: {},
    text_only: [],
    messages_only: [],
  });
  const onUseProfile = vi.fn(async (_: ApiProfile, __: string) => {});
  onboarding({ onUseProfile });
  fireEvent.change(screen.getByLabelText("API key"), { target: { value: " sk-ant-x " } });
  expect((screen.getByLabelText("Service") as HTMLSelectElement).value).toBe("Anthropic");
  click("Vérifier la clé");
  await screen.findByRole("button", { name: "Commencer" });
  click("Commencer");
  await waitFor(() => expect(onUseProfile).toHaveBeenCalledOnce());
  expect(onUseProfile.mock.lastCall![0].api_key).toBe("sk-ant-x");
});

test("a download shows its progress, and stops when the dialog goes away", async () => {
  backend.starter_model = () => ({ name: "Qwen3.5 4B", size: 2_000 });
  backend.install_starter_model = () => new Promise(() => {});
  const { unmount } = onboarding();
  fireEvent.click(await screen.findByRole("radio", { name: /Qwen3\.5 4B/ }));
  click("Télécharger et démarrer");
  const bar = await screen.findByRole("progressbar");
  act(() => progress(1_000));
  expect((bar as HTMLProgressElement).value).toBe(1_000);
  unmount();
  expect(calls).toContain("cancel_starter_model");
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
