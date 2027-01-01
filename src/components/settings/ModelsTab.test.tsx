// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { AgentStatus, ApiProbe, Config, LocalAgent } from "../../lib/types";
import type { Program } from "../../lib/models";
import { api } from "../../lib/api";
import { choicesOf, choose } from "../../lib/testSelect";
import { ModelsTab } from "./ModelsTab";

vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: vi.fn() }));
vi.mock("../../lib/api", () => ({
  api: {
    testApiConnection: vi.fn(),
    testApiModel: vi.fn(),
    localAgents: vi.fn(async (): Promise<LocalAgent[]> => []),
    agentStatus: vi.fn(async (): Promise<AgentStatus | null> => null),
    pickFolder: vi.fn(async () => null),
    agentModels: vi.fn(async () => ({ models: ["opus", "sonnet"] })),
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
  agent: { max_steps: 40, max_tokens: 0, subagents_enabled: true, subagent_models: [] },
} as unknown as Config;

/** Opens the page of a connection from the list. */
const openPage = (name = "DeepSeek") => fireEvent.click(screen.getByText(name).closest("button")!);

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
  openPage();
  expect(screen.queryByText("Adresse de l'API")).toBeNull();
  expect(screen.queryByText("Context window")).toBeNull();
  expect(
    screen.getByRole("button", {
      name: "Créer une clé sur platform.deepseek.com",
    }),
  ).toBeTruthy();
});

test("advanced settings show the technical fields", () => {
  show(true);
  openPage();
  expect(screen.getByText("Adresse de l'API")).toBeTruthy();
  expect(screen.getByText("Context window")).toBeTruthy();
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
  openPage();
  fireEvent.click(screen.getByRole("button", { name: "Vérifier la connexion" }));
  const key = screen.getByPlaceholderText("sk-…") as HTMLInputElement;
  fireEvent.change(key, { target: { value: "sk-nouvelle" } });
  await act(async () =>
    finish({
      models: ["deepseek-flash"],
      context_windows: { "deepseek-flash": 64_000 },
      text_only: [],
      messages_only: [],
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

test("without a local file the list offers to add one, on a page one can leave", () => {
  show(false);
  expect(screen.queryByText("Aucun fichier choisi")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un model local" }));
  expect(screen.getByLabelText("Chemin du model")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Toutes les connexions" }));
  expect(screen.getByRole("heading", { name: "Connexions" })).toBeTruthy();
  // Providers have a page of their own.
  expect(screen.queryByRole("button", { name: "Ajouter un provider" })).toBeNull();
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
  openPage("ds4");
  expect(screen.getByRole("group", { name: "Limites du model local" })).toBeTruthy();
  // 0 shows what the backend uses: LOCAL_STEPS and a quarter of the context.
  expect((screen.getByLabelText(/Étapes par message/) as HTMLInputElement).value).toBe("100");
  expect(screen.getByText(/16384 tokens/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText(/Étapes par message/), { target: { value: "250" } });
  const change = update.mock.calls.at(-1)![0] as (config: Config) => Config;
  expect(change(local).model.profiles[0].max_steps).toBe(250);
});

test("a DeepSeek model reads its thinking again until the user says no", () => {
  // As saved before that choice could be told apart.
  const reseller = {
    ...deepseek,
    base_url: "https://api.commandcode.ai/provider/v1",
    model: "deepseek/deepseek-v4.1-flash",
    keep_reasoning: false,
  };
  const shown = (profile: object) => {
    const config = {
      ...draft,
      model: { provider: "api", profiles: [profile], active_profile: "p1" },
    } as unknown as Config;
    const update = vi.fn();
    const view = render(
      <ModelsTab
        draft={config}
        update={update}
        expert
        models={[]}
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
      />,
    );
    openPage();
    const toggle = screen.getByLabelText(/Renvoyer le thinking/) as HTMLInputElement;
    const on = toggle.checked;
    fireEvent.click(toggle);
    const change = update.mock.calls.at(-1)![0] as (config: Config) => Config;
    view.unmount();
    return { on, after: change(config).model.profiles[0] };
  };
  const first = shown(reseller);
  expect(first.on).toBe(true);
  expect(first.after).toMatchObject({ keep_reasoning: false, drop_reasoning: true });
  const second = shown(first.after);
  expect(second.on).toBe(false);
  expect(second.after).toMatchObject({ keep_reasoning: true, drop_reasoning: false });
  expect(shown({ ...reseller, model: "z-ai/glm-5.3-flash" }).on).toBe(false);
});

test("a remote service has its own limits, following the Agent tab until changed", () => {
  const update = vi.fn();
  const config = { ...draft, agent: { ...draft.agent, max_steps: 10 } } as unknown as Config;
  render(
    <ModelsTab
      draft={config}
      update={update}
      expert
      models={[]}
      onRefreshModels={async () => {}}
      onOpenServer={() => {}}
    />,
  );
  openPage();
  expect(screen.queryByRole("group", { name: "Limites du model local" })).toBeNull();
  expect(screen.getByRole("group", { name: "Limites de ce model" })).toBeTruthy();
  const steps = screen.getByLabelText(/Étapes par message/) as HTMLInputElement;
  expect(steps.value).toBe("10");
  expect(screen.queryByRole("button", { name: "Suivre Réponses et limites" })).toBeNull();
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
      providers={Boolean(config.model.profiles[0].models)}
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
  openPage();
  expect(screen.queryByLabelText(/En-têtes HTTP/)).toBeNull();
  choose(screen.getByLabelText("Service"), "xAI (Grok)");
  expect(seen).toHaveBeenLastCalledWith({ "x-grok-conv-id": "{conversation}" });
  cleanup();

  // Saved before headers existed: one click adds what is missing, and keeps the user's own.
  const base_url = "https://api.commandcode.ai/provider/v1/";
  render(<Connected profile={{ base_url, headers: undefined }} seen={seen} />);
  openPage();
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
  openPage();
  choose(screen.getByLabelText("Service"), "Azure OpenAI");
  const check = () => screen.getByRole<HTMLButtonElement>("button", { name: /Vérifier/ });
  expect(check().disabled).toBe(true);
  fireEvent.change(screen.getByLabelText(/Adresse de l'API/), {
    target: { value: "https://essai.openai.azure.com/openai/v1" },
  });
  expect(check().disabled).toBe(false);
  expect(screen.getByLabelText("Service").textContent).toBe("Azure OpenAI");
  expect(seen).toHaveBeenLastCalledWith({ "api-key": "{key}" });
});

test("a provider brings all of its models, and a switch only says what the sub-agents may use", async () => {
  vi.mocked(api.testApiConnection).mockResolvedValue({
    models: ["petit", "voit", "claude"],
    context_windows: { voit: 64_000 },
    text_only: [],
    messages_only: ["claude"],
    latency_ms: 1,
  });
  let config = draft;
  function Stateful() {
    const [state, setState] = useState(draft);
    config = state;
    return (
      <ModelsTab
        providers
        draft={state}
        update={setState}
        expert={false}
        models={[]}
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
      />
    );
  }
  render(<Stateful />);
  fireEvent.click(screen.getByRole("button", { name: "Ajouter un provider" }));
  const services = screen.getByLabelText("Provider");
  // The API of a single maker has its place in the other list.
  expect(choicesOf(services)).not.toContain("DeepSeek");
  choose(services, "CommandCode");
  const allow = await screen.findByRole<HTMLInputElement>("switch", { name: /^voit / });
  const provider = () => config.model.profiles[1];
  // Usable at once, with the first of the list, and nothing to pick.
  expect(provider()).toMatchObject({ name: "CommandCode", model: "petit", models: [] });
  expect(screen.getAllByRole("switch", { name: /pour les subagents/ })).toHaveLength(3);
  const before = allow.checked;
  fireEvent.click(allow);
  expect(config.agent.subagent_models).toContainEqual({
    profile: provider().id,
    model: "voit",
    allowed: !before,
  });
  expect(provider()).toMatchObject({ model: "petit", models: [] });

  // All at once, or only what a search found.
  const allowed = () =>
    screen
      .getAllByRole<HTMLInputElement>("switch", { name: /pour les subagents/ })
      .map((item) => item.checked);
  fireEvent.click(screen.getByRole("button", { name: "Tout retirer" }));
  expect(allowed()).toEqual([false, false, false]);
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "voit" } });
  // A single result has its own switch: no button for all.
  expect(screen.queryByRole("button", { name: "Autoriser les résultats" })).toBeNull();
  fireEvent.click(screen.getByRole("switch", { name: /^voit / }));
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "" } });
  expect(allowed()).toEqual([false, true, false]);
  expect(screen.getByText("1 sur 3 pour les subagents")).toBeTruthy();

  // A model missing from the list is added by its name.
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "cache" } });
  fireEvent.click(screen.getByRole("button", { name: /Ajouter « cache »/ }));
  expect(provider().models?.map((item) => item.name)).toEqual(["cache"]);
  fireEvent.click(screen.getByRole("button", { name: "Retirer cache" }));
  expect(provider().models?.map((item) => item.name)).toEqual([]);
});

test("the page of a provider tells the model in use, the absent ones, and keeps a context once typed", async () => {
  vi.mocked(api.testApiConnection).mockResolvedValue({
    models: ["petit", "grok"],
    context_windows: { petit: 64_000 },
    text_only: [],
    messages_only: [],
    responses_only: ["grok"],
    left_out: ["embed-1"],
    latency_ms: 1,
  } as unknown as ApiProbe);
  const reseller = {
    ...deepseek,
    base_url: "https://openrouter.ai/api/v1",
    model: "petit",
    context_window: 64_000,
    models: [],
  };
  const saved = { config: draft };
  function Stateful() {
    const [state, setState] = useState({
      ...draft,
      model: { ...draft.model, profiles: [reseller] },
    } as unknown as Config);
    saved.config = state;
    return (
      <ModelsTab
        providers
        draft={state}
        update={setState}
        expert
        models={[]}
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
      />
    );
  }
  render(<Stateful />);
  openPage();
  const field = await screen.findByLabelText<HTMLInputElement>(/^Context window de petit/);
  const row = field.closest("li")!;
  expect(row.textContent).toContain("Choisi pour les nouvelles conversations");
  expect(screen.getByText(/^Absents.*embed-1/)).toBeTruthy();

  // Nothing is saved on the way, and typing there does not press the switch of the line.
  fireEvent.change(field, { target: { value: "20" } });
  expect(saved.config.model.profiles[0].context_window).toBe(64_000);
  fireEvent.change(field, { target: { value: "200000" } });
  fireEvent.blur(field);
  expect(saved.config.model.profiles[0].context_window).toBe(200_000);
  expect(saved.config.agent.subagent_models).toEqual([]);
  // The name of the line presses it.
  fireEvent.click(screen.getByText("grok"));
  expect(saved.config.agent.subagent_models).toContainEqual({
    profile: "p1",
    model: "grok",
    allowed: false,
  });
});

test("a provider whose list cannot be read says so, and still takes a model by name", async () => {
  vi.mocked(api.testApiConnection).mockRejectedValue("401");
  const seen = vi.fn();
  const profile = { base_url: "https://openrouter.ai/api/v1", models: [] };
  render(<Connected profile={profile} seen={seen} />);
  openPage();
  expect(await screen.findByText(/Liste illisible : 401/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Nom exact du model"), { target: { value: "a/b" } });
  fireEvent.click(screen.getByRole("button", { name: /Ajouter « a\/b »/ }));
  expect(screen.getByRole("button", { name: "Retirer a/b" })).toBeTruthy();
});

test("a provider is tested by having its model answer, and its list is read again on demand", async () => {
  const list = (...models: string[]) =>
    ({ models, context_windows: {}, text_only: [], messages_only: [] }) as unknown as ApiProbe;
  vi.mocked(api.testApiConnection).mockResolvedValue(list("a/b"));
  vi.mocked(api.testApiModel).mockRejectedValueOnce("clé refusée").mockResolvedValueOnce(420);
  const profile = { base_url: "https://openrouter.ai/api/v1", model: "a/b", models: [] };
  render(<Connected profile={profile} seen={vi.fn()} />);
  openPage();
  await screen.findByText("Models disponibles : 1");

  // The list is readable, the key is not good: the test says so.
  const check = () => screen.getByRole("button", { name: "Tester la connexion" });
  fireEvent.click(check());
  expect(await screen.findByText("clé refusée")).toBeTruthy();
  fireEvent.click(check());
  expect(await screen.findByText("Connexion réussie : a/b a répondu en 420 ms.")).toBeTruthy();
  expect(screen.queryByText("clé refusée")).toBeNull();

  const refresh = () =>
    fireEvent.click(screen.getByRole("button", { name: "Rafraîchir la liste" }));
  vi.mocked(api.testApiConnection).mockResolvedValue(list("a/b", "c/d"));
  refresh();
  // The old list stays meanwhile.
  expect(screen.getByRole("switch", { name: /^a\/b / })).toBeTruthy();
  expect(await screen.findByRole("switch", { name: /^c\/d / })).toBeTruthy();
  expect(api.testApiConnection).toHaveBeenLastCalledWith(expect.anything(), true);

  // A failure is told, and loses nothing.
  vi.mocked(api.testApiConnection).mockRejectedValue("503");
  refresh();
  expect(await screen.findByText("Liste illisible : 503")).toBeTruthy();
  expect(screen.getByRole("switch", { name: /^c\/d / })).toBeTruthy();
});

const agent = (program: Program, accounts: AgentStatus[]): LocalAgent => ({
  program,
  accounts,
  error: null,
});
const perso = { config_dir: "/moi/.claude-perso", signed_in: true, account: "abonnement Max" };

/** The providers page, with what it saves. */
function providersPage() {
  const saved = { config: draft };
  function Stateful() {
    const [state, setState] = useState(draft);
    saved.config = state;
    return (
      <ModelsTab
        providers
        draft={state}
        update={setState}
        expert={false}
        models={[]}
        onRefreshModels={async () => {}}
        onOpenServer={() => {}}
      />
    );
  }
  render(<Stateful />);
  return saved;
}

test("proposes each account of Claude Code, and connects them side by side", async () => {
  const pro = { config_dir: "", signed_in: true, account: "abonnement Team" };
  vi.mocked(api.localAgents).mockResolvedValue([agent("claude-code", [pro, perso])]);
  vi.mocked(api.agentStatus).mockImplementation(async (_, dir) => (dir ? perso : pro));
  const saved = providersPage();
  fireEvent.click(await screen.findByRole("button", { name: "Utiliser Claude Code" }));
  // Its page opens, with the models of the account and no key to fill.
  const model = await screen.findByLabelText(/Model/);
  await waitFor(() => expect(choicesOf(model)).toContain("sonnet"));
  expect(model.textContent).toBe("opus");
  expect(screen.queryByLabelText(/API key/)).toBeNull();
  fireEvent.change(screen.getByLabelText(/^Nom/), { target: { value: "Claude Pro" } });

  // Connected once: only the other one is still proposed.
  fireEvent.click(screen.getByRole("button", { name: "Tous les providers" }));
  const other = await screen.findByRole("button", { name: "Utiliser Claude Code perso" });
  expect(screen.queryByRole("button", { name: "Utiliser Claude Code" })).toBeNull();
  fireEvent.click(other);
  await screen.findByText(/abonnement Max, \/moi\/.claude-perso/);
  expect(api.agentModels).toHaveBeenLastCalledWith("claude-code", "/moi/.claude-perso");
  expect(saved.config.model.profiles.slice(-2)).toMatchObject([
    { name: "Claude Pro", base_url: "claude-code:", config_dir: "", model: "opus", api_key: "" },
    { name: "Claude Code perso", base_url: "claude-code:", config_dir: "/moi/.claude-perso" },
  ]);
});

test("takes the folder of an account it did not find, and says why it cannot", async () => {
  vi.mocked(api.localAgents).mockResolvedValue([agent("claude-code", [])]);
  vi.mocked(api.agentStatus).mockRejectedValueOnce("pas un dossier de Claude Code");
  const saved = providersPage();
  const folder = await screen.findByLabelText(/Dossier d'un autre compte/);
  fireEvent.change(folder, { target: { value: "~/Documents" } });
  fireEvent.click(screen.getByRole("button", { name: "Connecter" }));
  expect(await screen.findByText("pas un dossier de Claude Code")).toBeTruthy();
  expect(saved.config.model.profiles).toHaveLength(1);

  vi.mocked(api.agentStatus).mockResolvedValue(perso);
  fireEvent.change(folder, { target: { value: "~/.claude-perso" } });
  fireEvent.click(screen.getByRole("button", { name: "Connecter" }));
  await screen.findByText(/abonnement Max/);
  // The folder as Agion reads it, not as it was typed.
  expect(saved.config.model.profiles.at(-1)).toMatchObject({ config_dir: "/moi/.claude-perso" });
});

test("tells how to sign in when Claude Code has no account", async () => {
  vi.mocked(api.localAgents).mockResolvedValue([
    agent("claude-code", [{ config_dir: "", signed_in: false, account: "clé d'API" }]),
    { ...agent("gemini", []), error: "il ne répond pas" },
  ]);
  render(<Connected profile={{ models: [] }} seen={vi.fn()} />);
  expect(await screen.findByRole("button", { name: "Vérifier à nouveau" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: /Utiliser/ })).toBeNull();
  expect(screen.getByText("claude")).toBeTruthy();
  expect(screen.getByText("Gemini CLI : il ne répond pas")).toBeTruthy();
});

test("connects the other agents of the computer, each beside its own accounts", async () => {
  const plus = { config_dir: "", signed_in: true, account: "abonnement ChatGPT Go" };
  vi.mocked(api.localAgents).mockResolvedValue([
    agent("claude-code", [perso]),
    agent("codex", [plus]),
    agent("command-code", [{ ...plus, signed_in: false }]),
  ]);
  vi.mocked(api.agentStatus).mockResolvedValue(plus);
  vi.mocked(api.agentModels).mockResolvedValue({ models: ["gpt-5.5"] } as ApiProbe);
  const saved = providersPage();
  // Not signed in: what to run is told, and nothing to press.
  expect(await screen.findByText("command-code login")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Utiliser Command Code" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Utiliser Codex" }));
  await screen.findByText(/abonnement ChatGPT Go, dossier par défaut/);
  expect(saved.config.model.profiles.at(-1)).toMatchObject({
    name: "Codex",
    base_url: "codex:",
    model: "gpt-5.5",
  });

  // A folder goes to the agent chosen for it.
  fireEvent.click(screen.getByRole("button", { name: "Tous les providers" }));
  const target = await screen.findByLabelText("Agent de ce dossier");
  expect(screen.queryByRole("button", { name: "Utiliser Codex" })).toBeNull();
  choose(target, "Codex");
  fireEvent.change(screen.getByPlaceholderText("~/.codex-perso"), { target: { value: "/x" } });
  vi.mocked(api.agentStatus).mockResolvedValue({ ...plus, config_dir: "/x" });
  fireEvent.click(screen.getByRole("button", { name: "Connecter" }));
  await screen.findByText(/abonnement ChatGPT Go, \/x/);
  expect(api.agentStatus).toHaveBeenCalledWith("codex", "/x");
});
