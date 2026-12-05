// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { ModelsTab } from "./ModelsTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));

const deepseek = {
  id: "p1",
  name: "DeepSeek",
  base_url: "https://api.deepseek.com",
  api_key: "",
  model: "deepseek-flash",
  context_window: 1_000_000,
  keep_reasoning: true,
};
const draft = {
  model_path: null,
  model: { provider: "api", profiles: [deepseek], active_profile: "p1" },
  server: { ctx: 8192, gpu_layers: -1, threads: 0, kv_cache_type: "f16", extra_args: [] },
  ui: { theme: "system", expert_mode: false, chat_width: "medium" },
} as unknown as Config;

const show = (expert: boolean) =>
  render(
    <ModelsTab
      draft={draft}
      update={() => {}}
      expert={expert}
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />,
  );

afterEach(cleanup);

test("a known service hides its address and points to its key page", () => {
  show(false);
  expect(screen.queryByText("Adresse de l'API")).toBeNull();
  expect(screen.queryByText("Fenêtre de contexte")).toBeNull();
  expect(screen.getByRole("button", { name: "Créer une clé sur platform.deepseek.com" })).toBeTruthy();
});

test("advanced settings show the technical fields", () => {
  show(true);
  expect(screen.getByText("Adresse de l'API")).toBeTruthy();
  expect(screen.getByText("Fenêtre de contexte")).toBeTruthy();
});
