// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { SettingsTab } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { SettingsDialog } from "./SettingsDialog";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const CONFIG = testConfig;

/** Saves held until `finish()`; the stored config trims the workspace, like the backend normalizes. */
function setup(
  restart = false,
  onRestartServer = vi.fn(async () => {}),
  initialTab: SettingsTab = "permissions",
) {
  const pending: Array<() => void> = [];
  const onClose = vi.fn();
  function Host() {
    const [config, setConfig] = useState(CONFIG);
    return (
      <SettingsDialog
        config={config}
        initialTab={initialTab}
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

test("a page of one choice closes once saved, a page tuned little by little only says so", async () => {
  const { onClose, type, finish } = setup();
  type("/a");
  expect(saveButton().textContent).toBe("Enregistrer et fermer");
  fireEvent.click(saveButton());
  expect(onClose).not.toHaveBeenCalled();
  await finish();
  expect(onClose).toHaveBeenCalledWith(true);
  cleanup();

  const tuned = setup(false, undefined, "appearance");
  fireEvent.click(screen.getAllByRole("switch")[1]);
  expect(saveButton().textContent).toBe("Enregistrer");
  fireEvent.click(saveButton());
  await tuned.finish();
  expect(tuned.onClose).not.toHaveBeenCalled();
  expect(screen.getByText("Enregistré")).toBeTruthy();
});

test("showing the advanced settings, once saved, does not close them", async () => {
  const { onClose, finish } = setup();
  fireEvent.click(screen.getByRole("switch", { name: /Réglages avancés/ }));
  fireEvent.click(saveButton());
  await finish();
  expect(onClose).not.toHaveBeenCalled();
});

test("Ctrl+S keeps the dialog open and takes the stored values", async () => {
  const { onClose, workspace, type, finish } = setup();
  type(" /a ");
  fireEvent.keyDown(window, { key: "s", ctrlKey: true });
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
  const { onClose, type, finish } = setup(true, onRestartServer);
  expect(screen.queryByRole("button", { name: "Redémarrer le serveur" })).toBeNull();
  type("/a");
  fireEvent.click(saveButton());
  await finish();

  // It stays to offer it, on a page that closes otherwise.
  expect(onClose).not.toHaveBeenCalled();
  await act(async () =>
    fireEvent.click(screen.getByRole("button", { name: "Redémarrer le serveur" })),
  );
  expect(onRestartServer).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("button", { name: "Redémarrer le serveur" })).toBeNull();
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
  expect(page("Models et providers")).toBeTruthy();
  expect(page("Dossiers et autorisations")).toBeTruthy();
  // In use: seen without asking, next to the skills.
  fireEvent.click(page("Skills, plugins et MCP")!);
  expect(page("Serveurs MCP")).toBeTruthy();
  for (const name of ["Subagents", "Tools et web", "Web", "Plugins", "Tâches et hooks", "Hooks"])
    expect(page(name), name).toBeNull();

  fireEvent.click(screen.getByRole("switch", { name: /^Réglages avancés/ }));
  expect(page("Plugins")).toBeTruthy();
  // Leaving the advanced settings never takes away the tab being read.
  fireEvent.click(page("Tâches et hooks")!);
  fireEvent.click(page("Hooks")!);
  fireEvent.click(screen.getByRole("switch", { name: /^Réglages avancés/ }));
  // Alone on its page, it gives it its name.
  expect(page("Hooks")!.getAttribute("aria-current")).toBe("true");
  expect(page("Tâches planifiées")).toBeNull();
  expect(page("Tools et web")).toBeNull();
});

test("the line and the content come from the side of the tab left", () => {
  setup(false, undefined, "models");
  const models = screen.getByRole("button", { name: "Models" });
  const providers = screen.getByRole("button", { name: "Providers" });
  const place = (tab: HTMLElement, left: number, width: number) => {
    Object.defineProperty(tab, "offsetLeft", { value: left });
    Object.defineProperty(tab, "offsetWidth", { value: width });
  };
  place(models, 0, 50);
  place(providers, 70, 100);
  const side = () =>
    document.querySelector<HTMLElement>(".settings__page")!.style.getPropertyValue("--side");
  expect(side()).toBe("0");

  fireEvent.click(providers);
  expect(providers.getAttribute("aria-current")).toBe("true");
  expect(providers.style.getPropertyValue("--from")).toBe("-70px");
  expect(providers.style.getPropertyValue("--stretch")).toBe("-0.5");
  expect(side()).toBe("1");

  fireEvent.click(models);
  expect(models.style.getPropertyValue("--from")).toBe("70px");
  expect(models.style.getPropertyValue("--stretch")).toBe("1");
  expect(side()).toBe("-1");
});
