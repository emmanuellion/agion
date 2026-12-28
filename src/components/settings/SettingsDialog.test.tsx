// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { testConfig } from "../../lib/testConfig";
import { SettingsDialog } from "./SettingsDialog";

const CONFIG = testConfig;

/** Saves held until `finish()`; the stored config trims the workspace, like the backend normalizes. */
function setup(restart = false, onRestartServer = vi.fn(async () => {})) {
  const pending: Array<() => void> = [];
  const onClose = vi.fn();
  function Host() {
    const [config, setConfig] = useState(CONFIG);
    return (
      <SettingsDialog
        config={config}
        initialTab="permissions"
        models={[]}
        apiModels={{}}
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
  const workspace = () => screen.getByLabelText<HTMLInputElement>("Workspace");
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

test("the advanced pages wait behind the switch, except the ones in use", () => {
  const tool = { ...CONFIG.tools, mcp_servers: [{ name: "github" }] };
  render(
    <SettingsDialog
      config={{ ...CONFIG, tools: tool } as unknown as typeof CONFIG}
      initialTab="general"
      models={[]}
      apiModels={{}}
      appInfo={null}
      onClose={() => {}}
      onSave={async (config) => ({ config, restart: false })}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
      onRestartServer={async () => {}}
    />,
  );
  const page = (name: string) => screen.queryByRole("button", { name });
  expect(page("Models")).toBeTruthy();
  expect(page("Dossiers et autorisations")).toBeTruthy();
  // In use: seen without asking.
  expect(page("Serveurs MCP")).toBeTruthy();
  for (const name of ["Subagents", "Relecture", "Tools", "Web", "Plugins", "Hooks"])
    expect(page(name), name).toBeNull();
  expect(screen.getByText("7 pages de plus")).toBeTruthy();

  fireEvent.click(screen.getByRole("switch", { name: /^Réglages avancés/ }));
  expect(page("Hooks")).toBeTruthy();
  // Leaving the advanced settings never takes away the page being read.
  fireEvent.click(page("Hooks")!);
  fireEvent.click(screen.getByRole("switch", { name: /^Réglages avancés/ }));
  expect(page("Hooks")).toBeTruthy();
  expect(page("Plugins")).toBeNull();
});
