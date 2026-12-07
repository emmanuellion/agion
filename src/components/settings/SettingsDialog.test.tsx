// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { SettingsDialog } from "./SettingsDialog";

const CONFIG: Config = {
  model_path: null,
  model: { provider: "local", profiles: [], active_profile: "" },
  server: {
    port: 18080,
    ctx: 8192,
    gpu_layers: -1,
    threads: 0,
    parallel: 1,
    flash_attn: true,
    no_repack: false,
    lazy_mode: false,
    kv_cache_type: "f16",
    auto_start: true,
    extra_args: [],
    mmproj: "",
    startup_timeout_secs: 120,
    idle_unload_minutes: 0,
  },
  agent: {
    workspace: "/ws",
    approval_mode: "auto_safe",
    max_steps: 40,
    temperature: 0.3,
    top_p: 0.95,
    max_tokens: 4096,
    reasoning_effort: "medium",
    shell_enabled: true,
    sandbox_enabled: true,
    structured_tools: false,
    plan_mode: false,
    python_enabled: true,
    allow_outside_workspace: false,
    extra_allowed_paths: [],
    subagents_enabled: false,
    enabled_skills: [],
    preserve_reasoning: false,
    max_tool_output_chars: 16000,
    custom_instructions: "",
  },
  tools: {
    web_provider: "duckduckgo",
    brave_api_key: "",
    tavily_api_key: "",
    searxng_url: "",
    allowed_domains: [],
    max_results: 5,
    search_enabled: true,
    fetch_enabled: true,
    disabled: [],
    mcp_servers: [],
  },
  ui: { theme: "system", expert_mode: false, chat_width: "medium", starters: [] },
  projects: [],
  scheduled_tasks: [],
};

/** Saves held until `finish()`; the stored config trims the workspace, like the backend normalizes. */
function setup(restart = false, onRestartServer = vi.fn(async () => {})) {
  const pending: Array<() => void> = [];
  const onClose = vi.fn();
  function Host() {
    const [config, setConfig] = useState(CONFIG);
    return (
      <SettingsDialog
        config={config}
        initialTab="general"
        models={[]}
        appInfo={null}
        onClose={onClose}
        onSave={(next) =>
          new Promise((resolve) =>
            pending.push(() => {
              const saved = {
                ...next,
                agent: {
                  ...next.agent,
                  workspace: next.agent.workspace.trim(),
                },
              };
              setConfig(saved);
              resolve({ config: saved, restart });
            }),
          )
        }
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
        onRestartServer={onRestartServer}
      />
    );
  }
  render(<Host />);
  const workspace = () => screen.getByLabelText<HTMLInputElement>("Espace de travail");
  const type = (value: string) => fireEvent.change(workspace(), { target: { value } });
  const finish = () => act(async () => pending.shift()?.());
  return { onClose, workspace, type, finish };
}

const saveButton = () => screen.getByRole<HTMLButtonElement>("button", { name: /^Enregistr/ });

afterEach(cleanup);

test("saving keeps the dialog open and takes the stored values", async () => {
  const { onClose, workspace, type, finish } = setup();
  type(" /a ");
  fireEvent.click(saveButton());
  await finish();

  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Réglages" })).toBeTruthy();
  expect(workspace().value).toBe("/a");
  expect(saveButton().disabled).toBe(true);
  expect(screen.getByRole("button", { name: "Fermer" })).toBeTruthy();
  expect(screen.getByText("Enregistré")).toBeTruthy();
});

test("typing during a slow save is kept", async () => {
  const { onClose, workspace, type, finish } = setup();
  type("/a");
  fireEvent.click(saveButton());
  type("/a/b");
  await finish();

  expect(onClose).not.toHaveBeenCalled();
  expect(workspace().value).toBe("/a/b");
  expect(saveButton().disabled).toBe(false);
});

test("Escape with unsaved changes asks first, and Escape on the question keeps the settings", () => {
  const { onClose, type } = setup();
  type("/a");
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.getByRole("dialog", { name: "Quitter sans enregistrer ?" })).toBeTruthy();

  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog", { name: "Quitter sans enregistrer ?" })).toBeNull();
  expect(screen.getByRole("dialog", { name: "Réglages" })).toBeTruthy();
  expect(onClose).not.toHaveBeenCalled();

  fireEvent.keyDown(window, { key: "Escape" });
  fireEvent.click(screen.getByRole("button", { name: "Quitter sans enregistrer" }));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a saved server change offers a restart, which then goes away", async () => {
  const onRestartServer = vi.fn(async () => {});
  const { type, finish } = setup(true, onRestartServer);
  expect(screen.queryByRole("button", { name: "Redémarrer le serveur" })).toBeNull();
  type("/a");
  fireEvent.click(saveButton());
  await finish();

  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "Redémarrer le serveur" })),
  );
  expect(onRestartServer).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("button", { name: "Redémarrer le serveur" })).toBeNull();
});

test("Ctrl+S saves", async () => {
  const { workspace, type, finish } = setup();
  type("/a");
  fireEvent.keyDown(window, { key: "s", ctrlKey: true });
  await finish();
  expect(workspace().value).toBe("/a");
  expect(saveButton().disabled).toBe(true);
});
