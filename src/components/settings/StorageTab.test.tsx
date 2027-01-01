// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AppInfo, Config, Storage } from "../../lib/types";
import { testConfig } from "../../lib/testConfig";
import { StorageTab } from "./StorageTab";

const GB = 1024 ** 3;
const FULL: Storage = {
  total: 6 * GB,
  models: [
    { path: "/m/grand.gguf", name: "grand.gguf", size: 5 * GB, current: true, shared: false },
    { path: "/m/double.gguf", name: "double.gguf", size: GB, current: false, shared: true },
  ],
  parts: [
    { id: "voice", size: 500, can_empty: true },
    { id: "conversations", size: 400, can_empty: false },
    { id: "backups", size: 300, can_empty: true },
  ],
  journal: "/data/logs/agion.log",
};

let backend: Record<string, unknown> = {};
const calls: [string, unknown][] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (name: string, args: unknown) => {
    calls.push([name, args]);
    const answer = backend[name];
    if (answer instanceof Error) throw answer.message;
    return answer;
  }),
}));

let draft: Config;
const refresh = vi.fn(async () => {});
function open(appInfo: AppInfo | null = null, model_path: string | null = "/m/grand.gguf") {
  function Host() {
    const [config, setConfig] = useState<Config>({ ...testConfig, model_path });
    draft = config;
    return (
      <StorageTab expert={false} appInfo={appInfo} update={setConfig} onRefreshModels={refresh} />
    );
  }
  render(<Host />);
}
const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const confirm = (name: string) =>
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name }));
const called = (name: string) => calls.filter(([call]) => call === name).map(([, args]) => args);

beforeEach(() => {
  backend = { get_storage: FULL };
  calls.length = 0;
  refresh.mockClear();
});
afterEach(cleanup);

test("the page says what takes room, and only offers to empty what can be", async () => {
  open();
  expect(screen.getByRole("status").textContent).toBe("Calcul en cours…");
  await screen.findByText("grand.gguf");
  expect(screen.getByText("6 Go")).toBeTruthy();
  expect(screen.getByText(/aussi ailleurs sur ton disque/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Vider Dictée" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Vider Conversations" })).toBeNull();
});

test("a model is deleted once confirmed, and leaves the settings being edited", async () => {
  open();
  await screen.findByText("grand.gguf");
  click("Supprimer grand.gguf");
  expect(screen.getByRole("dialog").textContent).toContain("le model local de tes réglages");
  confirm("Annuler");
  expect(called("delete_model")).toEqual([]);

  backend.delete_model = { ...FULL, total: GB, models: [FULL.models[1]] };
  click("Supprimer grand.gguf");
  confirm("Supprimer le model");
  await waitFor(() => expect(screen.queryByText("grand.gguf")).toBeNull());
  expect(called("delete_model")).toEqual([{ path: "/m/grand.gguf" }]);
  expect(draft.model_path).toBeNull();
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
});

test("deleting another model keeps the one of the settings", async () => {
  open();
  await screen.findByText("double.gguf");
  backend.delete_model = { ...FULL, models: [FULL.models[0]] };
  click("Supprimer double.gguf");
  // The other copy is still there: no need to download it again.
  expect(screen.getByRole("dialog").textContent).toContain("reste en place");
  confirm("Supprimer le model");
  await waitFor(() => expect(screen.queryByText("double.gguf")).toBeNull());
  expect(draft.model_path).toBe("/m/grand.gguf");
});

test("a part is emptied after saying what is lost, and a failure is told", async () => {
  open();
  await screen.findByText("Dictée");
  click("Vider Fichiers d'avant les modifications");
  expect(screen.getByRole("dialog").textContent).toContain("ni annuler");
  backend.empty_storage = new Error("disque plein");
  confirm("Vider");
  await screen.findByText("disque plein");
  expect(called("empty_storage")).toEqual([{ part: "backups" }]);
  // Nothing went: the row is still there, ready for another try.
  expect(
    screen.getByRole<HTMLButtonElement>("button", {
      name: "Vider Fichiers d'avant les modifications",
    }).disabled,
  ).toBe(false);
});

test("the journal of errors opens from the page", async () => {
  open();
  await screen.findByText("Dictée");
  click("Ouvrir le journal");
  expect(called("open_local_path")).toEqual([
    { path: "/data/logs/agion.log", sessionId: null, force: false },
  ]);
});

test("Agion is only uninstalled once confirmed, with or without its data", async () => {
  backend.uninstall = new Error("Corbeille indisponible");
  open({ os: "macos" } as AppInfo);
  click("Garder mes données");
  expect(called("uninstall")).toEqual([]);
  confirm("Désinstaller");
  await screen.findByText(/Corbeille indisponible/);
  click("Tout supprimer");
  confirm("Tout supprimer");
  await waitFor(() =>
    expect(called("uninstall")).toEqual([
      { everything: false, english: false },
      { everything: true, english: false },
    ]),
  );
});

test("on Windows, the page says where to uninstall", () => {
  open({ os: "windows" } as AppInfo);
  expect(screen.getByText(/Applications installées/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Garder mes données" })).toBeNull();
});
