// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { loadLanguage } from "../../lib/i18n";
import { testConfig } from "../../lib/testConfig";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock("../../lib/api", () => ({
  api: new Proxy(
    {},
    {
      get: (_api, name) => async () =>
        name === "getApiUsage"
          ? { models: [], reference: null }
          : name === "getUsageReport"
            ? { today: "2027-01-01", lines: [], prices: [], warm: [] }
            : name === "fetchApiCredit"
              ? null
              : [],
    },
  ),
  errorMessage: String,
}));

const CONFIG: Config = {
  ...testConfig,
  model_path: "/m/small.gguf",
  agent: { ...testConfig.agent, subagents_enabled: true },
  ui: { ...testConfig.ui, language: "en", expert_mode: true },
};

afterEach(cleanup);

test("in English, every setting of the index is found in its tab, word for word", async () => {
  // As at launch: the language first, the components after, for the texts read at import.
  await loadLanguage("en");
  const { SettingsDialog } = await import("./SettingsDialog");
  const { SETTINGS } = await import("./searchIndex");
  render(
    <SettingsDialog
      config={CONFIG}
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
  const labels = () =>
    [...document.querySelectorAll(".settings__content :is(h3, .field__label, .toggle__label)")].map(
      (label) => label.textContent?.trim(),
    );
  for (const entry of SETTINGS) {
    // Shown only inside an API connection, which this configuration has none of.
    if (entry.label === "Usage and credit" || entry.label === "HTTP headers") continue;
    fireEvent.change(screen.getByLabelText("Search for a setting"), {
      target: { value: entry.label },
    });
    const results = within(screen.getByRole("group", { name: "Settings found" }));
    const result = results
      .queryAllByRole("button")
      .find((button) => button.firstChild?.textContent === entry.label);
    expect(result, `« ${entry.label} »`).toBeTruthy();
    fireEvent.click(result!);
    await waitFor(() => expect(labels(), entry.tab).toContain(entry.label));
  }
  // Every setting one by one: close to the usual 5 s on a slow computer.
}, 20_000);
