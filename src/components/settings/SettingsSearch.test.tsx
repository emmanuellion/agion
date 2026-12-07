// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "../../lib/types";
import { SettingsDialog } from "./SettingsDialog";
import { SETTINGS, searchSettings } from "./searchIndex";

// Every tab is opened here: whatever a tab asks the backend, it gets an empty answer.
vi.mock("../../lib/api", () => ({
  api: new Proxy(
    {},
    {
      get: (_api, name) => async () =>
        name === "getApiUsage"
          ? { models: [], reference: null }
          : name === "fetchApiCredit"
            ? null
            : [],
    },
  ),
  errorMessage: String,
}));

const CONFIG: Config = {
  // A local model in use: its settings are on screen in Modèles.
  model_path: "/m/petit.gguf",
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
  ui: { theme: "system", expert_mode: true, chat_width: "medium", starters: [] },
  projects: [],
  scheduled_tasks: [],
};

afterEach(cleanup);

function open(expert = true, config = CONFIG) {
  const onClose = vi.fn();
  render(
    <SettingsDialog
      config={{ ...config, ui: { ...config.ui, expert_mode: expert } }}
      initialTab="general"
      models={[]}
      appInfo={null}
      onClose={onClose}
      onSave={async (config) => ({ config, restart: false })}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
      onRestartServer={async () => {}}
    />,
  );
  return { onClose };
}

const field = () => screen.getByLabelText<HTMLInputElement>("Rechercher un réglage");
const type = (value: string) => fireEvent.change(field(), { target: { value } });
const found = () =>
  within(screen.getByRole("group", { name: "Réglages trouvés" })).queryAllByRole("button");
/** Labels of the tab on screen, as the search looks for them. */
const labels = () =>
  [...document.querySelectorAll(".settings__content :is(h3, .field__label, .toggle__label)")].map(
    (label) => label.textContent?.trim(),
  );

test("the search ignores case and accents, and knows other words for a setting", () => {
  const names = (query: string) => searchSettings(query).map((entry) => entry.label);
  expect(names("TEMPERATURE")).toEqual(["Température"]);
  expect(names("dark")).toEqual(["Thème"]);
  // Every word must be found, in the label or the other words.
  expect(names("gpu couches")).toEqual(["Couches sur le GPU"]);
  expect(names("gpu licorne")).toEqual([]);
  expect(names("   ")).toEqual([]);
  // A label that starts with the word, then labels that hold it, then the other words.
  expect(names("modèle")).toEqual([
    "Modèle local",
    "Décharger le modèle quand il ne sert pas",
    "Renvoyer la réflexion au modèle",
    "Outils proposés au modèle",
    "Connexions",
  ]);
  expect(searchSettings("e").length).toBe(8);
});

test("every setting of the index is found in its tab, word for word", async () => {
  open();
  // Shown only inside an API connection, which this configuration has none of.
  const inApiConnection = ["Consommation et crédit"];
  for (const entry of SETTINGS) {
    type(entry.label);
    const result = found().find((button) => button.firstChild?.textContent === entry.label);
    expect(result, `« ${entry.label} » absent des résultats`).toBeTruthy();
    fireEvent.click(result!);
    const expected = inApiConnection.includes(entry.label) ? entry.anchor : entry.label;
    await waitFor(() => expect(labels(), `onglet ${entry.tab}`).toContain(expected));
    // The search gives way to the tabs again, and the setting is marked.
    expect(field().value).toBe("");
    expect(document.querySelector(".is-sought")?.textContent).toContain(expected);
  }
});

test("a setting inside a connection that is not open opens that connection", async () => {
  const profile = {
    id: "p1",
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    api_key: "sk-x",
    model: "deepseek-flash",
  } as Config["model"]["profiles"][number];
  // The API answers: its connection is the one open in Modèles, the local model's is closed.
  open(false, { ...CONFIG, model: { provider: "api", profiles: [profile], active_profile: "p1" } });

  type("gpu");
  fireEvent.click(found()[0]);
  await waitFor(() => expect(labels()).toContain("Couches sur le GPU"));
  expect(document.querySelector(".is-sought")?.textContent).toContain("Couches sur le GPU");

  // And back to the API connection for what only it has.
  type("crédit restant");
  fireEvent.click(found()[0]);
  await waitFor(() => expect(labels()).toContain("Consommation et crédit"));
  expect(document.querySelector(".is-sought h3")?.textContent).toBe("Consommation et crédit");
});

test("an advanced setting turns the advanced settings on", async () => {
  open(false);
  const advanced = screen.getByRole<HTMLInputElement>("switch", { name: "Réglages avancés" });
  expect(advanced.checked).toBe(false);
  type("temperature");
  expect(found().map((button) => button.textContent)).toEqual(["TempératureAgent, avancé"]);
  fireEvent.click(found()[0]);
  await waitFor(() => expect(labels()).toContain("Température"));
  expect(advanced.checked).toBe(true);
  expect(screen.getByRole("button", { name: "Agent" }).getAttribute("aria-current")).toBe("true");
});

test("Enter opens the first setting found, and Escape empties the search before it closes anything", () => {
  const { onClose } = open();
  type("licorne");
  expect(screen.getByText("Aucun réglage trouvé.")).toBeTruthy();
  expect(found()).toHaveLength(0);
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(field().value).toBe("");
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "Général" })).toBeTruthy();

  type("bac a sable");
  fireEvent.keyDown(field(), { key: "Enter" });
  expect(labels()).toContain("Bac à sable pour Python et le shell");
  // Empty again, Escape is the dialog's.
  fireEvent.keyDown(field(), { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});
