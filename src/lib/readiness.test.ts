import { expect, test, vi } from "vitest";
import type { ApiProfile, AppInfo, Config, ServerStatus } from "./types";
import { BLANK } from "./services";
import { testConfig } from "./testConfig";
import { readiness } from "./readiness";

const local: Config = { ...testConfig, model_path: "/m/petit.gguf" };
const api = (profile: Partial<ApiProfile>): Config => ({
  ...testConfig,
  model: {
    provider: "api",
    active_profile: "p",
    profiles: [{ ...BLANK, id: "p", ...profile }],
  },
});
const server = (state: string, unloaded = false) => ({ state, unloaded }) as ServerStatus;
const fix = () => ({
  openModels: vi.fn(),
  loadModel: vi.fn(),
  openServer: vi.fn(),
  startServer: vi.fn(),
});
const look = (own: Config, status: ServerStatus | null, fixes = fix(), config = own) =>
  readiness(own, { config, server: status, appInfo: null as AppInfo | null }, fixes);

test("a model ready to answer blocks nothing, whatever the local server does", () => {
  const free = { blocked: null, notice: null };
  expect(look(local, server("running"))).toEqual(free);
  expect(look(api({ base_url: "https://x.fr/v1", model: "m" }), server("stopped"))).toEqual(free);
});

test("a lost or unfinished connection sends to the settings", () => {
  const fixes = fix();
  const gone = look(
    { ...api({}), model: { ...api({}).model, active_profile: "autre" } },
    null,
    fixes,
  );
  expect(gone.blocked).toBe("Choisis un autre model pour écrire");
  gone.notice?.run();
  expect(fixes.openModels).toHaveBeenCalledOnce();
  expect(look(api({ base_url: "https://x.fr/v1" }), null).notice?.text).toContain("incomplet");
  expect(look(testConfig, null).notice?.text).toContain("Aucun model local");
});

test("a conversation on another local model offers to load it", () => {
  const fixes = fix();
  const other = { ...local, model_path: "/m/grand.gguf" };
  look(other, server("running"), fixes, local).notice?.run();
  expect(fixes.loadModel).toHaveBeenCalledWith("/m/grand.gguf");
});

test("a stopped server offers its start, a broken one its log, an unloaded one just the message", () => {
  const fixes = fix();
  look(local, server("stopped"), fixes).notice?.run();
  expect(fixes.startServer).toHaveBeenCalledOnce();
  look(local, server("error"), fixes).notice?.run();
  expect(fixes.openServer).toHaveBeenCalledOnce();
  expect(look(local, server("stopped", true)).blocked).toBeNull();
  expect(look(local, server("starting"))).toEqual({
    blocked: "Le model charge, encore un instant",
    notice: null,
  });
});
