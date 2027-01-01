import type {
  ApiProbe,
  ApiProfile,
  Config,
  ModelCandidate,
  SessionModel,
  SettingsTab,
} from "./types";
import { activeProfile, modelDisplayName, plain } from "./format";

/** Connection of the models that run on this computer, as LOCAL_CONNECTION in config.rs. */
export const LOCAL = "local";

/** The agents of this computer that can hold a conversation, as Program in config.rs. */
export const PROGRAMS = {
  "claude-code": { name: "Claude Code", login: "claude" },
  codex: { name: "Codex", login: "codex login" },
  "command-code": { name: "Command Code", login: "command-code login" },
  gemini: { name: "Gemini CLI", login: "gemini" },
  opencode: { name: "OpenCode", login: "opencode auth login" },
  cursor: { name: "Cursor", login: "cursor-agent login" },
};
export type Program = keyof typeof PROGRAMS;

/** Stands for an address in the connection of an agent. */
export const programUrl = (program: Program) => `${program}:`;

export function programOf(url: string | undefined): Program | undefined {
  const id = url?.endsWith(":") ? url.slice(0, -1) : "";
  return Object.hasOwn(PROGRAMS, id) ? (id as Program) : undefined;
}

/** The server runs on this computer: same rule as ApiProfile::is_local. */
export function isLocalUrl(url: string): boolean {
  try {
    const name = new URL(url).hostname.replace(/^\[|\]$/g, "");
    return name === "localhost" || name === "::1" || /^127(\.\d{1,3}){3}$/.test(name);
  } catch {
    return false;
  }
}

/** Whether earlier thinking goes back to the model: same rule as Config::preserve_reasoning. */
export const keepsReasoning = (profile: ApiProfile, agent: Config["agent"]): boolean =>
  isLocalUrl(profile.base_url)
    ? profile.keep_reasoning
    : !profile.drop_reasoning &&
      (agent.preserve_reasoning ||
        profile.keep_reasoning ||
        profile.model.toLowerCase().includes("deepseek"));

/** The agent behind a connection. It holds whole conversations: it does not serve the sub-agents. */
export const agentOf = (config: Config, id: string): Program | undefined =>
  programOf(config.model.profiles.find((profile) => profile.id === id)?.base_url);

/** Past this many models, a service only offers its own to the sub-agents: MAX_PER_SERVICE in models.rs. */
const MAX_PER_SERVICE = 30;

/** Page of the settings with the connection in use: a provider has its own. */
export const modelsTab = (config: Config): SettingsTab =>
  config.model.provider === "api" && activeProfile(config)?.models ? "providers" : "models";

export interface ModelChoice {
  /** Id of its connection, or LOCAL. */
  profile: string;
  /** Its name there; the path of the file for a local one. */
  model: string;
  contextWindow?: number;
  /** Undefined when the service was not asked, like the next one. */
  textOnly?: boolean;
  messagesApi?: boolean;
  responsesApi?: boolean;
  /** Name of its connection, when another one has a model of the same name. */
  origin?: string;
}

export interface ModelGroup {
  id: string;
  name: string;
  models: ModelChoice[];
}

/** A model of a connection, with what the user set for it, else what the service says. */
export function choiceOf(profile: ApiProfile, model: string, probe?: ApiProbe | null): ModelChoice {
  const set = profile.models?.find((item) => item.name === model);
  return {
    profile: profile.id,
    model,
    contextWindow: set?.context_window ?? probe?.context_windows[model],
    textOnly: probe?.text_only.includes(model),
    messagesApi: probe?.messages_only.includes(model),
    responsesApi: probe ? Boolean(probe.responses_only?.includes(model)) : undefined,
  };
}

/** What changes in a connection once this model is the one in use. */
export function inUse(profile: ApiProfile, choice: ModelChoice): Partial<ApiProfile> {
  const same = choice.model === profile.model;
  return {
    model: choice.model,
    context_window: choice.contextWindow ?? profile.context_window,
    text_only: choice.textOnly ?? (same && profile.text_only),
    messages_api: choice.messagesApi ?? (same && profile.messages_api),
    responses_api: choice.responsesApi ?? (same && Boolean(profile.responses_api)),
  };
}

/** Every model known, by connection. The one set in a connection is always there, answering or not. */
export function modelGroups(
  config: Config,
  apiModels: Record<string, ApiProbe>,
  localModels: ModelCandidate[],
): ModelGroup[] {
  const paths = [config.model_path, ...localModels.map((item) => item.path)];
  const groups: ModelGroup[] = [
    {
      id: LOCAL,
      name: "Sur cet ordinateur",
      models: [...new Set(paths)].flatMap((model) => (model ? [{ profile: LOCAL, model }] : [])),
    },
    ...config.model.profiles.map((profile): ModelGroup => {
      const probe = apiModels[profile.id];
      // At a provider, those the user named may be missing from its list.
      const named = profile.models?.map((item) => item.name) ?? [];
      return {
        id: profile.id,
        name: profile.name,
        models: [...new Set([profile.model, ...(probe?.models ?? []), ...named])]
          .filter(Boolean)
          .map((model) => choiceOf(profile, model, probe)),
      };
    }),
  ];
  const owners = new Map<string, number>();
  for (const { models } of groups) {
    for (const name of new Set(models.map(nameKey))) owners.set(name, (owners.get(name) ?? 0) + 1);
  }
  return groups
    .filter((group) => group.models.length > 0)
    .map((group) => ({
      ...group,
      models: group.models.map((choice) =>
        owners.get(nameKey(choice))! > 1 ? { ...choice, origin: group.name } : choice,
      ),
    }));
}

const nameKey = (choice: ModelChoice) => choiceLabel(choice).toLowerCase();

export function choiceLabel(choice: ModelChoice): string {
  return choice.profile === LOCAL
    ? modelDisplayName(choice.model).replace(/\.gguf$/i, "")
    : choice.model;
}

/** Its name, with its connection when the name alone does not tell which one it is. */
export const fullLabel = (choice: ModelChoice): string =>
  [choiceLabel(choice), choice.origin].filter(Boolean).join(", ");

/** The settings with another model in use. */
export function withModel(config: Config, choice: ModelChoice): Config {
  if (choice.profile === LOCAL) {
    return {
      ...config,
      model_path: choice.model,
      model: { ...config.model, provider: "local" },
    };
  }
  return {
    ...config,
    model: {
      provider: "api",
      active_profile: choice.profile,
      profiles: config.model.profiles.map((profile) =>
        profile.id === choice.profile ? { ...profile, ...inUse(profile, choice) } : profile,
      ),
    },
  };
}

/** The model and the effort these settings use, to keep with a conversation. */
export function sessionModel(config: Config): SessionModel {
  const profile = config.model.provider === "api" ? activeProfile(config) : undefined;
  return {
    profile: profile?.id ?? LOCAL,
    model: profile?.model ?? config.model_path ?? "",
    context_window: profile?.context_window ?? 0,
    text_only: profile?.text_only ?? false,
    messages_api: profile?.messages_api ?? false,
    responses_api: profile?.responses_api ?? false,
    effort: config.agent.reasoning_effort,
  };
}

/** The settings as a conversation uses them: with its own model. Same rules as SessionModel in sessions.rs. */
export function configOf(config: Config, own: SessionModel | null | undefined): Config {
  if (!own) return config;
  const profile = config.model.profiles.find((item) => item.id === own.profile);
  const set = profile?.models?.find((item) => item.name === own.model);
  // Still the one set there: the settings of the connection hold.
  const there = profile?.model === own.model;
  const next = withModel(config, {
    profile: own.profile,
    model: own.model,
    contextWindow: there ? undefined : (set?.context_window ?? (own.context_window || undefined)),
    textOnly: there ? undefined : own.text_only,
    messagesApi: there ? undefined : own.messages_api,
    responsesApi: there ? undefined : Boolean(own.responses_api),
  });
  return { ...next, agent: { ...next.agent, reasoning_effort: own.effort } };
}

/** Whether a sub-agent may use a model without a word of the user. Same rule as of_service in models.rs. */
function allowedByDefault(config: Config, group: ModelGroup, model: string): boolean {
  const own = config.model.profiles.find((profile) => profile.id === group.id)?.model;
  return group.models.length <= MAX_PER_SERVICE || model === own;
}

export function subagentAllowed(config: Config, group: ModelGroup, model: string): boolean {
  const rule = config.agent.subagent_models.find(
    (item) => item.profile === group.id && item.model === model,
  );
  return rule?.allowed ?? allowedByDefault(config, group, model);
}

/**
 * The rules once these models are allowed or not. The other models of the connection
 * keep what the screen shows: the default depends on how many it has, and a list that
 * grows would otherwise change them all.
 */
export function setSubagentsAllowed(
  config: Config,
  group: ModelGroup,
  models: string[],
  allowed: boolean,
): Config["agent"]["subagent_models"] {
  const listed = new Set([...group.models.map((item) => item.model), ...models]);
  const changed = new Set(models);
  return [
    ...config.agent.subagent_models.filter(
      (item) => item.profile !== group.id || !listed.has(item.model),
    ),
    ...[...listed].map((model) => ({
      profile: group.id,
      model,
      allowed: changed.has(model) ? allowed : subagentAllowed(config, group, model),
    })),
  ];
}

/** The models of a connection a search finds: by their name, else with that of the connection. */
export function found(query: string, group: ModelGroup): ModelChoice[] {
  const named = group.models.filter((item) => matches(query, choiceLabel(item)));
  return named.length > 0
    ? named
    : group.models.filter((item) => matches(query, choiceLabel(item), group.name));
}

/** Whether every word typed is in one of the texts, whatever the case or the accents. */
export function matches(query: string, ...texts: Array<string | undefined>): boolean {
  const text = plain(texts.join(" "));
  return plain(query)
    .split(/\s+/)
    .every((word) => text.includes(word));
}
