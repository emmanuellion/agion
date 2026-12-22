// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { ApiProbe, Config } from "../../lib/types";
import { api } from "../../lib/api";
import { ModelsTab } from "./ModelsTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
vi.mock("../../lib/api", () => ({
  api: {
    testApiConnection: vi.fn(),
    // The usage section under each API connection loads these on mount.
    getApiUsage: vi.fn(async () => ({ models: [], reference: null })),
    fetchApiCredit: vi.fn(async () => null),
  },
  errorMessage: String,
}));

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
  server: {
    ctx: 8192,
    gpu_layers: -1,
    threads: 0,
    kv_cache_type: "f16",
    extra_args: [],
  },
  ui: { theme: "system", expert_mode: false, chat_width: "medium", starters: [] },
  agent: { max_steps: 40, max_tokens: 0 },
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
  expect(
    screen.getByRole("button", {
      name: "Créer une clé sur platform.deepseek.com",
    }),
  ).toBeTruthy();
});

test("advanced settings show the technical fields", () => {
  show(true);
  expect(screen.getByText("Adresse de l'API")).toBeTruthy();
  expect(screen.getByText("Fenêtre de contexte")).toBeTruthy();
});

test("a key typed during the connection test is kept when the test ends", async () => {
  let finish: (probe: ApiProbe) => void = () => {};
  vi.mocked(api.testApiConnection).mockReturnValue(new Promise((resolve) => (finish = resolve)));
  function Stateful() {
    const [config, setConfig] = useState(draft);
    return (
      <ModelsTab
        draft={config}
        update={setConfig}
        expert={false}
        models={[]}
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
      />
    );
  }
  render(<Stateful />);
  fireEvent.click(screen.getByRole("button", { name: "Vérifier la connexion" }));
  const key = screen.getByPlaceholderText("sk-…") as HTMLInputElement;
  fireEvent.change(key, { target: { value: "sk-nouvelle" } });
  await act(async () =>
    finish({
      models: ["deepseek-flash"],
      context_windows: { "deepseek-flash": 64_000 },
    } as unknown as ApiProbe),
  );
  expect(key.value).toBe("sk-nouvelle");
});

test("removing the local model hands the conversation to the API", () => {
  let config = {
    ...draft,
    model_path: "/m/olala.gguf",
    model: { ...draft.model, provider: "local" },
  } as Config;
  render(
    <ModelsTab
      draft={config}
      update={(change) => (config = change(config))}
      expert={false}
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />,
  );
  fireEvent.click(screen.getByRole("button", { name: "Supprimer olala.gguf" }));
  expect(config.model_path).toBeNull();
  expect(config.model).toMatchObject({ provider: "api", active_profile: "p1" });
});

test("without a local file the list offers to add one", () => {
  show(false);
  expect(screen.queryByText("Aucun fichier choisi")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un modèle local" }));
  expect(screen.getByText("Aucun fichier choisi")).toBeTruthy();
});

test("a model served on this computer gets its own limits", () => {
  const ds4 = {
    ...deepseek,
    id: "ds4",
    name: "ds4",
    base_url: "http://127.0.0.1:8000/v1",
    model: "mistral-5-nano",
    context_window: 65_536,
    keep_reasoning: false,
    max_steps: 0,
    max_tokens: 0,
  };
  const local = {
    ...draft,
    model: { provider: "api", profiles: [ds4], active_profile: "ds4" },
  } as unknown as Config;
  const update = vi.fn();
  render(
    <ModelsTab
      draft={local}
      update={update}
      expert={false}
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />,
  );
  expect(screen.getByRole("group", { name: "Limites du modèle local" })).toBeTruthy();
  // 0 shows what the backend uses: LOCAL_STEPS and a quarter of the context.
  expect((screen.getByLabelText(/Étapes par message/) as HTMLInputElement).value).toBe("100");
  expect(screen.getByText(/16384 tokens/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText(/Étapes par message/), { target: { value: "250" } });
  const change = update.mock.calls.at(-1)![0] as (config: Config) => Config;
  expect(change(local).model.profiles[0].max_steps).toBe(250);
});

test("a remote service has its own limits, following the Agent tab until changed", () => {
  const update = vi.fn();
  const config = { ...draft, agent: { ...draft.agent, max_steps: 10 } } as unknown as Config;
  render(
    <ModelsTab
      draft={config}
      update={update}
      expert={false}
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />,
  );
  expect(screen.queryByRole("group", { name: "Limites du modèle local" })).toBeNull();
  expect(screen.getByRole("group", { name: "Limites de ce modèle" })).toBeTruthy();
  const steps = screen.getByLabelText(/Étapes par message/) as HTMLInputElement;
  expect(steps.value).toBe("10");
  expect(screen.queryByRole("button", { name: "Suivre l'onglet Agent" })).toBeNull();
  fireEvent.change(steps, { target: { value: "120" } });
  const change = update.mock.calls.at(-1)![0] as (config: Config) => Config;
  expect(change(config).model.profiles[0].max_steps).toBe(120);
});

/** The tab with one connection, kept up to date as the user edits it. */
function Connected({ profile, seen }: { profile: object; seen: (headers: object) => void }) {
  const [config, setConfig] = useState({
    ...draft,
    model: { provider: "api", profiles: [{ ...deepseek, ...profile }], active_profile: "p1" },
  } as unknown as Config);
  seen(config.model.profiles[0].headers);
  return (
    <ModelsTab
      draft={config}
      update={(change) => setConfig(change)}
      expert={false}
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />
  );
}

test("a service that asks for a header gets it, on a new connection and on an old one", () => {
  const seen = vi.fn();
  render(<Connected profile={{}} seen={seen} />);
  expect(screen.queryByLabelText(/En-têtes HTTP/)).toBeNull();
  fireEvent.change(screen.getByLabelText(/1\. Service/), { target: { value: "CommandCode" } });
  expect(seen).toHaveBeenLastCalledWith({ "CommandCode-Session-Id": "{conversation}" });
  cleanup();

  // Saved before headers existed: one click adds what is missing, and keeps the user's own.
  const base_url = "https://api.commandcode.ai/provider/v1/";
  render(<Connected profile={{ base_url, headers: undefined }} seen={seen} />);
  const text = () => screen.getByLabelText<HTMLTextAreaElement>(/En-têtes HTTP/);
  fireEvent.change(text(), { target: { value: "X-Mien: a:b" } });
  fireEvent.click(screen.getByRole("button", { name: /CommandCode demande/ }));
  expect(seen).toHaveBeenLastCalledWith({
    "X-Mien": "a:b",
    "CommandCode-Session-Id": "{conversation}",
  });
  expect(text().value).toBe("X-Mien: a:b\nCommandCode-Session-Id: {conversation}");
  expect(screen.queryByRole("button", { name: /CommandCode demande/ })).toBeNull();
});

test("an address with a part of the user's own is asked for, and still known once filled", () => {
  const seen = vi.fn();
  render(<Connected profile={{}} seen={seen} />);
  fireEvent.change(screen.getByLabelText(/1\. Service/), { target: { value: "Azure OpenAI" } });
  const check = () => screen.getByRole<HTMLButtonElement>("button", { name: /Vérifier/ });
  expect(check().disabled).toBe(true);
  fireEvent.change(screen.getByLabelText(/Adresse de l'API/), {
    target: { value: "https://essai.openai.azure.com/openai/v1" },
  });
  expect(check().disabled).toBe(false);
  expect(screen.getByLabelText<HTMLSelectElement>(/1\. Service/).value).toBe("Azure OpenAI");
  expect(seen).toHaveBeenLastCalledWith({ "api-key": "{key}" });
});
