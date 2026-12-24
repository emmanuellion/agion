// @vitest-environment jsdom
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Config, Plugin } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { PluginsTab } from "./PluginsTab";

const PLUGIN: Plugin = {
  name: "ventes",
  version: "1.2.0",
  description: "Tools de vente",
  source: "acme/plugins#ventes",
  skills: [{ name: "devis", description: "Prépare un devis" }],
  servers: [{ name: "ventes-crm", runs: "node <plugin>/serveur.js" }],
  variables: ["CRM_KEY"],
  ignored: ["hooks"],
};
const api = vi.hoisted(() => ({
  listPlugins: vi.fn(),
  installPlugin: vi.fn(),
  deletePlugin: vi.fn(),
}));
vi.mock("../../lib/api", () => ({ api, errorMessage: String }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

let latest: Config;
function Host() {
  const [draft, setDraft] = useState<Config>(testConfig);
  latest = draft;
  return <PluginsTab draft={draft} update={(change) => setDraft(change)} expert={false} />;
}
afterEach(cleanup);

test("a repository with several plugins asks which one, then installs it switched off", async () => {
  api.listPlugins.mockResolvedValueOnce([]).mockResolvedValueOnce([]).mockResolvedValue([PLUGIN]);
  api.installPlugin
    .mockResolvedValueOnce({
      choose: [{ name: "ventes", description: "Tools de vente", source: PLUGIN.source }],
    })
    .mockResolvedValueOnce({ plugin: PLUGIN });
  render(<Host />);
  fireEvent.change(await screen.findByLabelText("Adresse du plugin"), {
    target: { value: "acme/plugins" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Installer" }));
  fireEvent.click(await screen.findByRole("button", { name: /^ventes/ }));

  // What it runs is on screen before anything is enabled.
  expect(await screen.findByText("node <plugin>/serveur.js")).toBeTruthy();
  expect(api.installPlugin.mock.calls).toEqual([["acme/plugins"], [PLUGIN.source]]);
  expect(latest.plugins).toEqual([]);

  fireEvent.click(screen.getByRole("switch", { name: /^ventes/ }));
  fireEvent.change(screen.getByLabelText("CRM_KEY"), { target: { value: "k" } });
  expect(latest.plugins).toEqual([{ name: "ventes", enabled: true, variables: { CRM_KEY: "k" } }]);

  api.listPlugins.mockResolvedValue([]);
  fireEvent.click(screen.getByRole("button", { name: "Supprimer" }));
  await screen.findByText("Aucun plugin pour l'instant.");
  expect(latest.plugins).toEqual([]);
});

test("the built-in plugins are on, and can be switched off", () => {
  api.listPlugins.mockResolvedValue([]);
  render(<Host />);
  fireEvent.click(screen.getByRole("switch", { name: /Compteur de tokens/ }));
  expect(latest.ui.token_counter).toBe(false);
  fireEvent.click(screen.getByRole("switch", { name: /Minuteur du cache/ }));
  expect(latest.ui.cache_meter).toBe(false);
});

test("a refused installation says why", async () => {
  api.listPlugins.mockResolvedValue([]);
  api.installPlugin.mockRejectedValueOnce("rien d'utilisable ici");
  render(<Host />);
  fireEvent.change(await screen.findByLabelText("Adresse du plugin"), { target: { value: "a/b" } });
  fireEvent.click(screen.getByRole("button", { name: "Installer" }));
  expect((await screen.findByRole("alert")).textContent).toContain("rien d'utilisable");
});
