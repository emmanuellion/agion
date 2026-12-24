import { useState, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { Check, ChevronLeft, ChevronRight, Plus, Trash2 } from "lucide-react";
import type { ApiProbe, ApiProfile, Config, ModelCandidate, ServerConfig } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { CLAUDE_CODE, choiceOf, inUse, isLocalUrl } from "../../lib/models";
import { cn, formatBytes, modelDisplayName } from "../../lib/format";
import {
  Field,
  LinesField,
  NumberField,
  Section,
  Segmented,
  Toggle,
  type TabProps,
} from "./fields";
import { pairsText, parsePairs } from "./McpServerForm";
import { ClaudeCodeForm, ClaudeCodeOffer } from "./ClaudeCode";
import { ProviderModels } from "./ProviderModels";
import { UsageSection } from "./UsageSection";

/** A service: picking it fills the technical fields of a profile, its headers included. */
interface Service extends Partial<ApiProfile> {
  name: string;
  base_url: string;
  /** One account for the models of many makers. PROVIDER_HOSTS in config.rs holds the same. */
  reseller?: boolean;
  /** Page where the user creates a key. */
  keys?: string;
  /** Headers it accepts without asking for them; an empty value is for the user to fill. */
  optional?: Record<string, string>;
}

const PRESETS: Service[] = [
  {
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    model: "deepseek-flash",
    context_window: 1_000_000,
    keep_reasoning: true,
    keys: "https://platform.deepseek.com/api_keys",
  },
  {
    name: "OpenAI",
    base_url: "https://api.openai.com/v1",
    keys: "https://platform.openai.com/api-keys",
    optional: { "OpenAI-Organization": "", "OpenAI-Project": "" },
  },
  {
    name: "Anthropic",
    base_url: "https://api.anthropic.com/v1",
    keys: "https://platform.claude.com/settings/keys",
    // Its list of models refuses the key as a bearer token.
    headers: { "x-api-key": "{key}", "anthropic-version": "2023-06-01" },
  },
  {
    name: "OpenRouter",
    reseller: true,
    base_url: "https://openrouter.ai/api/v1",
    keys: "https://openrouter.ai/keys",
    optional: { "HTTP-Referer": "", "X-OpenRouter-Title": "" },
  },
  {
    name: "Mistral",
    base_url: "https://api.mistral.ai/v1",
    keys: "https://console.mistral.ai/api-keys",
  },
  {
    name: "CommandCode",
    reseller: true,
    base_url: "https://api.commandcode.ai/provider/v1",
    keys: "https://commandcode.ai/studio",
    headers: { "CommandCode-Session-Id": "{conversation}" },
  },
  {
    name: "xAI (Grok)",
    base_url: "https://api.grok.com/v1",
    keys: "https://console.x.ai",
    // This one and the next: the same server for a whole conversation, whose cache is reused.
    headers: { "x-grok-conv-id": "{conversation}" },
  },
  {
    name: "Fireworks",
    reseller: true,
    base_url: "https://api.fireworks.ai/inference/v1",
    keys: "https://app.fireworks.ai/settings/users/api-keys",
    headers: { "x-session-affinity": "{conversation}" },
  },
  {
    name: "Hugging Face",
    reseller: true,
    base_url: "https://router.huggingface.co/v1",
    keys: "https://huggingface.co/settings/tokens",
    optional: { "X-HF-Bill-To": "" },
  },
  {
    name: "Azure OpenAI",
    base_url: "https://RESSOURCE.openai.azure.com/openai/v1",
    headers: { "api-key": "{key}" },
  },
  {
    name: "Cloudflare Workers AI",
    reseller: true,
    base_url: "https://api.cloudflare.com/client/v4/accounts/COMPTE/ai/v1",
    headers: { "x-session-affinity": "{conversation}" },
  },
  {
    name: "Ollama",
    base_url: "http://127.0.0.1:11434/v1",
    context_window: 32_000,
  },
  {
    name: "LM Studio",
    base_url: "http://127.0.0.1:1234/v1",
    context_window: 32_000,
  },
  {
    name: "llama.cpp",
    base_url: "http://127.0.0.1:8080/v1",
    context_window: 32_000,
  },
  {
    name: "vLLM",
    base_url: "http://127.0.0.1:8000/v1",
    context_window: 32_000,
  },
];

const BLANK: ApiProfile = {
  id: "",
  name: "Nouvelle API",
  base_url: "",
  api_key: "",
  model: "",
  context_window: 128_000,
  keep_reasoning: false,
  text_only: false,
  max_steps: 0,
  max_tokens: 0,
  headers: {},
  messages_api: false,
  models: null,
};

const BLANK_PROVIDER: ApiProfile = { ...BLANK, name: "Nouveau provider", models: [] };

/** An address with a part only the user knows (RESSOURCE, COMPTE). */
const incomplete = (url: string) => /\b(RESSOURCE|COMPTE)\b/.test(url);

/** The service behind an address, also once its own part is filled in. */
function serviceAt(url: string): Service | undefined {
  return PRESETS.find((preset) => {
    const pattern = preset.base_url
      .replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
      .replace(/RESSOURCE|COMPTE/, "[^/.]+");
    return new RegExp(`^${pattern}/*$`, "i").test(url.trim());
  });
}

/** Id of the local llama.cpp entry in the list; API profiles use their own id. */
const LOCAL = "local";

interface Props extends TabProps {
  /** Lists the providers, each with the models of many makers, instead of the single models. */
  providers?: boolean;
  models: ModelCandidate[];
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}

/** A line of the two lists of connections. */
interface Row {
  id: string;
  name: string;
  meta: string;
  incomplete: boolean;
  /** Null for the local model. */
  profile: ApiProfile | null;
}

/** Steps of a local profile left at 0, as LOCAL_STEPS in config.rs. */
const LOCAL_STEPS = 100;

function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}

export function ModelsTab({
  providers = false,
  draft,
  update,
  expert,
  models,
  onRefreshModels,
  onOpenServer,
}: Props) {
  const { provider, profiles, active_profile } = draft.model;
  const activeId = provider === "api" ? active_profile : LOCAL;
  /** The connection whose page is open; null shows the list. */
  const [openId, setOpenId] = useState<string | null>(null);
  const [removed, setRemoved] = useState<{
    profile: ApiProfile;
    index: number;
    wasActive: boolean;
  } | null>(null);
  const current = profiles.find((item) => item.id === openId) ?? null;

  const setModel = (patch: Partial<typeof draft.model>) =>
    update((config) => ({ ...config, model: { ...config.model, ...patch } }));

  const add = (blank: ApiProfile) => {
    const id = `api-${Date.now().toString(36)}`;
    // Becomes the model in use only when nothing usable is selected yet.
    const nothingUsable = provider === "local" && !draft.model_path;
    setModel({
      profiles: [...profiles, { ...blank, id }],
      ...(nothingUsable ? { provider: "api" as const, active_profile: id } : {}),
    });
    setOpenId(id);
    setRemoved(null);
  };

  const remove = (profile: ApiProfile) => {
    const index = profiles.findIndex((item) => item.id === profile.id);
    const rest = profiles.filter((item) => item.id !== profile.id);
    const wasActive = activeId === profile.id;
    if (wasActive) {
      setModel({
        profiles: rest,
        active_profile: rest[0]?.id ?? "",
        provider: rest.length > 0 ? "api" : "local",
      });
    } else {
      setModel({ profiles: rest });
    }
    setRemoved({ profile, index, wasActive });
  };

  const restore = () => {
    if (!removed) return;
    const { profile, index, wasActive } = removed;
    update((config) => {
      const list = [...config.model.profiles];
      list.splice(Math.min(index, list.length), 0, profile);
      return {
        ...config,
        model: {
          ...config.model,
          profiles: list,
          ...(wasActive ? { provider: "api" as const, active_profile: profile.id } : {}),
        },
      };
    });
    setRemoved(null);
  };

  // Needs an API to answer instead: the app cannot run with no connection.
  const removeLocal = () => {
    const next = profiles.find((item) => item.id === active_profile) ?? profiles[0];
    update((config) => ({
      ...config,
      model_path: null,
      model: { ...config.model, provider: "api", active_profile: next.id },
    }));
    setRemoved(null);
  };

  // Without a file the local entry goes away, unless it is the only one.
  const localListed = Boolean(draft.model_path) || profiles.length === 0;
  const rows: Row[] = [
    ...(localListed
      ? [
          {
            id: LOCAL,
            name: draft.model_path ? modelDisplayName(draft.model_path) : "Model local",
            meta: draft.model_path ? "Sur cet ordinateur, avec llama.cpp" : "Aucun fichier choisi",
            incomplete: !draft.model_path,
            profile: null,
          },
        ]
      : []),
    ...profiles.map((profile) => ({
      id: profile.id,
      name: profile.name || "Sans nom",
      meta: [
        profile.model || "Model à choisir",
        profile.base_url === CLAUDE_CODE
          ? "avec le programme de cet ordinateur"
          : profile.base_url && host(profile.base_url),
      ]
        .filter(Boolean)
        .join(", "),
      incomplete: !profile.model || !profile.base_url,
      profile,
    })),
  ];

  const item = (row: Row) => (
    <li key={row.id} className="connection">
      <button
        type="button"
        className="connection__main"
        // The search of the settings opens a connection by its kind.
        data-connection={row.profile ? "api" : "local"}
        onClick={() => setOpenId(row.id)}
        aria-current={row.id === activeId}
      >
        <span className="connection__name">{row.name}</span>
        <span className={cn("connection__meta", row.incomplete && "is-incomplete")}>
          {row.meta}
        </span>
      </button>
      {row.id === activeId && !row.incomplete && <span className="connection__used">Utilisée</span>}
      {row.profile || (draft.model_path && profiles.length > 0) ? (
        <button
          type="button"
          className="icon-button connection__remove"
          aria-label={`Supprimer ${row.name}`}
          title="Supprimer"
          onClick={() => (row.profile ? remove(row.profile) : removeLocal())}
        >
          <Trash2 size={15} aria-hidden />
        </button>
      ) : (
        <span className="connection__remove" aria-hidden />
      )}
      <ChevronRight size={15} className="connection__chevron" aria-hidden />
    </li>
  );
  const undo = removed && (
    <p className="connections__undo" role="status">
      « {removed.profile.name || "Sans nom"} » retiré de la liste.{" "}
      <button type="button" className="link" onClick={restore}>
        Rétablir
      </button>
    </p>
  );

  const change = (id: string, patch: Partial<ApiProfile>) =>
    // From the latest config: a connection test ends after edits made meanwhile.
    update((config) => ({
      ...config,
      model: {
        ...config.model,
        profiles: config.model.profiles.map((item) =>
          item.id === id ? { ...item, ...patch } : item,
        ),
      },
    }));

  if (openId !== null) {
    return (
      <div className="connection-page">
        {/* Takes the focus of the row just opened, which is gone. */}
        <button
          type="button"
          className="ghost connection-page__back"
          autoFocus
          onClick={() => setOpenId(null)}
        >
          <ChevronLeft size={15} aria-hidden />
          {providers ? "Tous les providers" : "Toutes les connexions"}
        </button>
        {current?.base_url === CLAUDE_CODE ? (
          <ClaudeCodeForm profile={current} onChange={(patch) => change(current.id, patch)} />
        ) : current ? (
          <>
            <ApiProfileForm
              profile={current}
              draft={draft}
              update={update}
              expert={expert}
              onChange={(patch) => change(current.id, patch)}
            />
            <UsageSection profile={current} expert={expert} />
          </>
        ) : (
          <LocalModel
            draft={draft}
            update={update}
            expert={expert}
            models={models}
            onRefreshModels={onRefreshModels}
            onOpenServer={onOpenServer}
          />
        )}
      </div>
    );
  }

  const list = (
    <Section
      title={providers ? "Comptes" : "Connexions"}
      description={
        providers
          ? "Un seul compte pour les models de plusieurs éditeurs."
          : "Un model sur cet ordinateur, ou l'API d'un éditeur."
      }
    >
      <ul className="connections">
        {rows.filter((row) => Boolean(row.profile?.models) === providers).map(item)}
        <li>
          <button
            type="button"
            className="connection__add"
            onClick={() => add(providers ? BLANK_PROVIDER : BLANK)}
          >
            <Plus size={15} aria-hidden />
            {providers ? "Ajouter un provider" : "Connecter une API"}
          </button>
        </li>
        {!providers && !localListed && (
          <li>
            <button type="button" className="connection__add" onClick={() => setOpenId(LOCAL)}>
              <Plus size={15} aria-hidden />
              Ajouter un model local
            </button>
          </li>
        )}
      </ul>
      {undo}
    </Section>
  );
  return (
    <>
      {list}
      {providers && !profiles.some((profile) => profile.base_url === CLAUDE_CODE) && (
        <ClaudeCodeOffer
          onConnect={(model) =>
            add({
              ...BLANK_PROVIDER,
              name: "Claude Code",
              base_url: CLAUDE_CODE,
              model,
              context_window: 200_000,
            })
          }
        />
      )}
    </>
  );
}

function ApiProfileForm({
  profile,
  draft,
  update,
  expert,
  onChange,
}: {
  profile: ApiProfile;
  onChange: (patch: Partial<ApiProfile>) => void;
} & Pick<TabProps, "draft" | "update" | "expert">) {
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);
  const service = serviceAt(profile.base_url);
  const provider = Boolean(profile.models);
  const services = PRESETS.filter((preset) => Boolean(preset.reseller) === provider);

  const pickService = (name: string) => {
    const preset = PRESETS.find((item) => item.name === name);
    if (!preset) return;
    // The profile keeps a name the user typed, and takes the service name otherwise.
    const renamed =
      [BLANK.name, BLANK_PROVIDER.name].includes(profile.name) ||
      PRESETS.some((item) => item.name === profile.name);
    onChange({
      ...preset,
      name: renamed ? preset.name : profile.name,
      model: preset.model ?? "",
      keep_reasoning: preset.keep_reasoning ?? false,
      headers: preset.headers ?? {},
      messages_api: false,
      // What was set at another provider has other names here.
      ...(provider ? { models: [] } : {}),
    });
    setProbe(null);
    setProbeError(null);
  };

  const test = async () => {
    setProbing(true);
    setProbe(null);
    setProbeError(null);
    try {
      const result = await api.testApiConnection(profile);
      setProbe(result);
      const model = profile.model || result.models[0];
      // The service knows its context window better than a default does.
      if (model) onChange(inUse(profile, choiceOf(profile, model, result)));
    } catch (cause) {
      setProbeError(errorMessage(cause));
    } finally {
      setProbing(false);
    }
  };

  // After a successful test the model is picked from what the service lists.
  const listed = probe?.models.length
    ? [...new Set([...(profile.model ? [profile.model] : []), ...probe.models])]
    : null;

  const onThisComputer = Boolean(service?.base_url.startsWith("http://127.0.0.1"));
  const local = isLocalUrl(profile.base_url);
  const keyHint = service?.keys ? (
    <button type="button" className="link" onClick={() => void openUrl(service.keys!)}>
      Créer une clé sur {host(service.keys)}
    </button>
  ) : onThisComputer ? (
    `Inutile pour ${service?.name} sur cet ordinateur : laisse vide.`
  ) : (
    "Laisse vide si le service n'en demande pas."
  );
  const pickModel = (model: string) => onChange(inUse(profile, choiceOf(profile, model, probe)));

  return (
    <>
      <Section title={profile.name || "Nouvelle connexion"}>
        <div className="grid">
          <Field label={provider ? "Provider" : "Service"} wide={!expert}>
            <select
              value={services.find((item) => item === service)?.name ?? ""}
              onChange={(event) => pickService(event.target.value)}
            >
              <option value="">
                {provider ? "Autre provider compatible OpenAI" : "Autre service compatible OpenAI"}
              </option>
              {services.map((preset) => (
                <option key={preset.name}>{preset.name}</option>
              ))}
            </select>
          </Field>
          {expert && (
            <Field label="Nom affiché">
              <input
                value={profile.name}
                onChange={(event) => onChange({ name: event.target.value })}
              />
            </Field>
          )}
          {/* A known service fills its address; only another service or expert mode asks for it. */}
          {(expert || !service || incomplete(service.base_url)) && (
            <Field
              label="Adresse de l'API"
              hint={
                incomplete(profile.base_url)
                  ? "Remplace le mot en majuscules par le tien : il est propre à ton compte."
                  : "L'adresse de base, souvent terminée par /v1, sans /chat/completions."
              }
              wide
            >
              <input
                value={profile.base_url}
                placeholder="http://127.0.0.1:8080/v1"
                spellCheck={false}
                onChange={(event) => onChange({ base_url: event.target.value })}
              />
            </Field>
          )}
          <label className="field field--wide">
            <span className="field__label">API key</span>
            <input
              type="password"
              value={profile.api_key}
              placeholder={onThisComputer ? "Pas de clé" : "sk-…"}
              autoComplete="off"
              onChange={(event) => onChange({ api_key: event.target.value })}
            />
            <span className="hint">
              {keyHint}
              {expert && " Vide : la variable d'environnement AGION_API_KEY est utilisée."}
            </span>
          </label>
          <HeadersField
            key={service?.name ?? ""}
            service={service}
            headers={profile.headers ?? {}}
            expert={expert}
            onChange={(headers) => onChange({ headers })}
          />
        </div>

        {!provider && (
          <>
            <div className="field">
              <div className="row">
                <button
                  type="button"
                  className="button"
                  onClick={() => void test()}
                  disabled={probing || !profile.base_url.trim() || incomplete(profile.base_url)}
                >
                  {probing ? "Vérification" : "Vérifier la connexion"}
                </button>
                {probe && (
                  <span className="row__ok">
                    Connexion réussie : {probe.models.length} models disponibles.
                  </span>
                )}
              </div>
              {probeError && <p className="form-error">{probeError}</p>}
            </div>

            <div className="grid">
              <Field
                label="Model"
                hint={listed ? undefined : "Vérifie la connexion pour voir la liste des models."}
                wide={!expert}
              >
                {listed ? (
                  <select value={profile.model} onChange={(event) => pickModel(event.target.value)}>
                    {listed.map((model) => (
                      <option key={model}>{model}</option>
                    ))}
                  </select>
                ) : (
                  <input
                    value={profile.model}
                    placeholder="nom-du-modele"
                    spellCheck={false}
                    onChange={(event) =>
                      onChange({ model: event.target.value, messages_api: false })
                    }
                  />
                )}
              </Field>
              {expert && !local && (
                <NumberField
                  label="Context window"
                  hint="En tokens. Remplie par la vérification quand le service la donne. Sert à décider quand résumer la conversation."
                  value={profile.context_window}
                  min={2048}
                  max={2_000_000}
                  step={1000}
                  onChange={(context_window) => onChange({ context_window })}
                />
              )}
            </div>
          </>
        )}
      </Section>
      {provider && (
        <ProviderModels
          profile={profile}
          ready={Boolean(profile.base_url.trim()) && !incomplete(profile.base_url)}
          expert={expert}
          draft={draft}
          update={update}
          onChange={onChange}
        />
      )}
      {(local || expert || profile.max_steps > 0 || profile.max_tokens > 0) && (
        <Section title="Fonctionnement">
          {!local && expert && (
            <Toggle
              checked={profile.keep_reasoning}
              onChange={(keep_reasoning) => onChange({ keep_reasoning })}
              label="Renvoyer le thinking au model"
              description="Certains services, dont DeepSeek, refusent une conversation avec tools si le model ne retrouve pas son thinking précédent."
            />
          )}
          {local ? (
            <LocalLimits
              profile={profile}
              onChange={onChange}
              onReadServer={() => void test()}
              reading={probing}
            />
          ) : (
            <RemoteLimits
              profile={profile}
              agent={draft.agent}
              expert={expert}
              onChange={onChange}
            />
          )}
        </Section>
      )}
    </>
  );
}

/** Headers of a connection, with those its service asks for or accepts one click away. */
function HeadersField({
  service,
  headers,
  expert,
  onChange,
}: {
  service: Service | undefined;
  headers: Record<string, string>;
  expert: boolean;
  onChange: (headers: Record<string, string>) => void;
}) {
  // The text is the user's while they type: a click on the button redraws it.
  const [added, setAdded] = useState(0);
  const present = new Set(Object.keys(headers).map((name) => name.toLowerCase()));
  const missing = Object.entries({ ...service?.headers, ...service?.optional }).filter(
    ([name]) => !present.has(name.toLowerCase()),
  );
  const wanted = Object.keys(service?.headers ?? {}).some(
    (name) => !present.has(name.toLowerCase()),
  );
  const own = Object.keys(service?.headers ?? {}).map((name) => name.toLowerCase());
  // A known service with the headers it asks for, and no others, keeps the simple form.
  if (!expert && service && !wanted && [...present].every((name) => own.includes(name)))
    return null;
  return (
    <div className="field field--wide">
      <label className="field">
        <span className="field__label">En-têtes HTTP</span>
        <textarea
          key={added}
          rows={Math.max(2, present.size)}
          defaultValue={pairsText(headers, ": ")}
          placeholder="X-Session-Id: {conversation}"
          spellCheck={false}
          onChange={(event) => onChange(parsePairs(event.target.value, ":"))}
        />
        <span className="hint">
          Seulement si le service en demande. Un par ligne : Nom: valeur. {"{conversation}"} devient
          l'identifiant de la conversation, {"{key}"} ta clé d'API. Sans valeur, l'en-tête n'est pas
          envoyé.
        </span>
      </label>
      {service && missing.length > 0 && (
        <button
          type="button"
          className="link"
          onClick={() => {
            onChange({ ...headers, ...Object.fromEntries(missing) });
            setAdded(added + 1);
          }}
        >
          Ajouter ce que {service.name} {wanted ? "demande" : "accepte"} :{" "}
          {missing.map(([name]) => name).join(", ")}
        </button>
      )}
    </div>
  );
}

/** Answer length the backend picks for an API model left on automatic (output_limit). */
function remoteAutoTokens(window: number): number {
  return Math.max(
    256,
    Math.min(Math.max(Math.floor((window * 128) / 1000), 4096), Math.floor(window / 4)),
  );
}

/** Limits of an API model. Left empty, they follow the Agent tab. */
function RemoteLimits({
  profile,
  agent,
  expert,
  onChange,
}: {
  profile: ApiProfile;
  agent: Config["agent"];
  expert: boolean;
  onChange: (patch: Partial<ApiProfile>) => void;
}) {
  const whose = profile.models ? "ce provider" : "ce model";
  const ownSteps = profile.max_steps > 0;
  const ownTokens = profile.max_tokens > 0;
  const followed =
    agent.max_tokens > 0
      ? `${agent.max_tokens} tokens`
      : `automatique, ${remoteAutoTokens(profile.context_window)} tokens`;
  return (
    <div className="field field--wide" role="group" aria-label={`Limites de ${whose}`}>
      <span className="field__label">Limites de {whose}</span>
      <span className="hint">
        Tant que tu ne les changes pas, elles suivent la page Réponses et limites.
      </span>
      <div className="grid">
        <div className="field">
          <NumberField
            label="Étapes par message"
            hint={
              ownSteps
                ? `Propre à ${whose}. Onglet Agent : ${agent.max_steps}.`
                : "Allers-retours entre le model et ses tools. Un site ou une refonte en demande des dizaines."
            }
            value={profile.max_steps || agent.max_steps}
            min={1}
            max={500}
            onChange={(max_steps) => onChange({ max_steps })}
          />
          {ownSteps && (
            <button type="button" className="link" onClick={() => onChange({ max_steps: 0 })}>
              Suivre Réponses et limites
            </button>
          )}
        </div>
        {(expert || ownTokens) && (
          <div className="field">
            <span className="field__label">Longueur d'une réponse</span>
            <Segmented
              label={`Longueur d'une réponse de ${whose}`}
              value={ownTokens ? "fixed" : "agent"}
              options={[
                { id: "agent", label: "Onglet Agent" },
                { id: "fixed", label: "Fixe" },
              ]}
              onChange={(mode) => {
                if (mode === "agent") onChange({ max_tokens: 0 });
                else if (!ownTokens)
                  onChange({ max_tokens: remoteAutoTokens(profile.context_window) });
              }}
            />
            {ownTokens ? (
              <input
                type="number"
                aria-label={`Longueur d'une réponse de ${whose} en tokens`}
                value={profile.max_tokens}
                min={64}
                max={128_000}
                step={256}
                onChange={(event) => onChange({ max_tokens: Number(event.target.value) })}
              />
            ) : (
              <span className="hint">
                Comme dans Réponses et limites : {followed}, thinking compris.
              </span>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

type Limits = { max_steps: number; context: number; max_tokens: number };

/** Limits of a model on this computer: they replace the Agent tab's for it. */
function LimitsFields({
  value,
  onChange,
  contextHint,
  contextAction,
  children,
}: {
  value: Limits;
  onChange: (patch: Partial<Limits>) => void;
  contextHint: string;
  contextAction?: ReactNode;
  children?: ReactNode;
}) {
  const auto = value.max_tokens === 0;
  return (
    <div className="field field--wide" role="group" aria-label="Limites du model local">
      <span className="field__label">Limites du model local</span>
      <span className="hint">
        Ce model tourne sur cet ordinateur. Ces réglages remplacent ceux de Réponses et limites pour
        lui seul.
      </span>
      <div className="grid">
        <NumberField
          label="Étapes par message"
          hint="Allers-retours entre le model et ses tools. Un site ou une refonte en demande des dizaines : un fichier par étape."
          value={value.max_steps || LOCAL_STEPS}
          min={1}
          max={500}
          onChange={(max_steps) => onChange({ max_steps })}
        />
        <div className="field">
          <NumberField
            label="Context window"
            hint={contextHint}
            value={value.context}
            min={2048}
            max={2_000_000}
            step={1024}
            onChange={(context) => onChange({ context })}
          />
          {contextAction}
        </div>
        <div className="field">
          <span className="field__label">Longueur d'une réponse</span>
          <Segmented
            label="Longueur d'une réponse du model local"
            value={auto ? "auto" : "fixed"}
            options={[
              { id: "auto", label: "Automatique" },
              { id: "fixed", label: "Fixe" },
            ]}
            onChange={(mode) => {
              if (mode === "auto") onChange({ max_tokens: 0 });
              else if (auto) onChange({ max_tokens: Math.min(32_768, value.context / 4) });
            }}
          />
          {auto ? (
            <span className="hint">
              Un quart du context ({Math.floor(value.context / 4)} tokens), thinking compris.
            </span>
          ) : (
            <input
              type="number"
              aria-label="Longueur d'une réponse du model local en tokens"
              value={value.max_tokens}
              min={64}
              max={Math.floor(value.context / 4)}
              step={256}
              onChange={(event) => onChange({ max_tokens: Number(event.target.value) })}
            />
          )}
        </div>
      </div>
      {children}
    </div>
  );
}

/** Limits of a local server reached as an API (ds4, LM Studio, Ollama…). */
function LocalLimits({
  profile,
  onChange,
  onReadServer,
  reading,
}: {
  profile: ApiProfile;
  onChange: (patch: Partial<ApiProfile>) => void;
  onReadServer: () => void;
  reading: boolean;
}) {
  return (
    <LimitsFields
      value={{ ...profile, context: profile.context_window }}
      onChange={({ context, ...patch }) =>
        onChange(context === undefined ? patch : { ...patch, context_window: context })
      }
      contextHint="En tokens, celle du serveur (--ctx). Si elle est plus grande, Agion la ramène à celle du serveur à chaque message."
      contextAction={
        <button type="button" className="link" onClick={onReadServer} disabled={reading}>
          {reading ? "Lecture du serveur" : "Lire la taille sur le serveur"}
        </button>
      }
    >
      <Toggle
        checked={profile.keep_reasoning}
        onChange={(keep_reasoning) => onChange({ keep_reasoning })}
        label="Renvoyer le thinking au model"
        description="Déconseillé en local : un vieux thinking peut citer une instruction qui ne vaut plus (plan mode), et il empêche le serveur de réutiliser son cache."
      />
    </LimitsFields>
  );
}

function LocalModel({ draft, update, expert, models, onRefreshModels, onOpenServer }: Props) {
  const [refreshing, setRefreshing] = useState(false);
  const server = draft.server;
  const setPath = (model_path: string | null) => update((config) => ({ ...config, model_path }));
  const setServer = (patch: Partial<ServerConfig>) =>
    update((config) => ({ ...config, server: { ...config.server, ...patch } }));

  const pickGguf = async (apply: (path: string) => void) => {
    try {
      const [picked] = await api.pickFile(["gguf"], false);
      if (picked) apply(picked);
    } catch {
      // The path can still be typed by hand.
    }
  };
  const browse = () => pickGguf(setPath);
  const refresh = async () => {
    setRefreshing(true);
    await onRefreshModels().finally(() => setRefreshing(false));
  };

  return (
    <>
      <Section
        title="Model local"
        description={
          expert
            ? "Un fichier .gguf lancé par llama.cpp sur cet ordinateur. Sur Apple Silicon, préfère la version bf16. Sur processeur seul, une version quantifiée (q5_k_m ou q6_k)."
            : "Un fichier de model (.gguf) qui tourne sur cet ordinateur, sans connexion."
        }
      >
        {models.length > 0 && (
          <ul className="choices">
            {models.map((model) => (
              <li key={model.path}>
                <button
                  type="button"
                  className={cn("choice", draft.model_path === model.path && "is-selected")}
                  onClick={() => setPath(model.path)}
                  title={model.path}
                >
                  <span className="choice__name">{model.name}</span>
                  <span className="choice__meta">
                    {formatBytes(model.size)}, {model.source}
                  </span>
                  {draft.model_path === model.path && <Check size={14} aria-hidden />}
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="field-row">
          <input
            value={draft.model_path ?? ""}
            placeholder="Chemin du fichier .gguf"
            aria-label="Chemin du model"
            spellCheck={false}
            onChange={(event) => setPath(event.target.value || null)}
          />
          <button type="button" className="button" onClick={() => void browse()}>
            Parcourir
          </button>
          {draft.model_path && (
            <button
              type="button"
              className="button button--quiet-danger"
              onClick={() => setPath(null)}
            >
              Retirer
            </button>
          )}
        </div>
        <p className="hint">
          {models.length === 0 &&
            !draft.model_path &&
            "Aucun .gguf trouvé dans Téléchargements, Bureau, Documents ou le dossier de models d'Agion. "}
          <button
            type="button"
            className="link"
            onClick={() => void refresh()}
            disabled={refreshing}
          >
            {refreshing ? "Recherche en cours" : "Chercher à nouveau"}
          </button>
        </p>
        {expert && (
          <Field
            label="Lecture d'images (facultatif)"
            hint="Le fichier mmproj-….gguf publié avec un model multimodal. Active le tool view_image, utilise plus de mémoire. Redémarre le serveur après un changement."
            wide
          >
            <div className="field-row">
              <input
                value={server.mmproj}
                placeholder="Chemin du fichier mmproj .gguf"
                spellCheck={false}
                onChange={(event) => setServer({ mmproj: event.target.value })}
              />
              <button
                type="button"
                className="button"
                onClick={() => void pickGguf((mmproj) => setServer({ mmproj }))}
              >
                Parcourir
              </button>
              {server.mmproj && (
                <button
                  type="button"
                  className="button button--quiet-danger"
                  onClick={() => setServer({ mmproj: "" })}
                >
                  Retirer
                </button>
              )}
            </div>
          </Field>
        )}
      </Section>

      <Section
        title="Serveur local"
        description={
          expert
            ? "Ces paramètres sont lus au démarrage du serveur. Redémarre-le après un changement."
            : "Le programme qui fait tourner le model sur cet ordinateur."
        }
      >
        <Toggle
          checked={server.auto_start}
          onChange={(auto_start) => setServer({ auto_start })}
          label="Démarrer le serveur à l'ouverture d'Agion"
        />
        <Field
          label="Décharger le model quand il ne sert pas"
          hint="Libère la mémoire après ce temps sans message. Le model se recharge au message suivant, ce qui prend quelques secondes."
        >
          <select
            value={server.idle_unload_minutes}
            onChange={(event) => setServer({ idle_unload_minutes: Number(event.target.value) })}
          >
            {/* A value saved by hand stays selectable. */}
            {[...new Set([0, 5, 15, 30, 60, server.idle_unload_minutes])]
              .sort((a, b) => a - b)
              .map((minutes) => (
                <option key={minutes} value={minutes}>
                  {minutes === 0 ? "Jamais" : `Après ${minutes} minutes`}
                </option>
              ))}
          </select>
        </Field>
        <button type="button" className="link" onClick={onOpenServer}>
          Voir l'état et le journal du serveur
        </button>
        {draft.model_path && (
          <LimitsFields
            value={{ ...server, context: server.ctx }}
            onChange={({ context, ...patch }) =>
              setServer(context === undefined ? patch : { ...patch, ctx: context })
            }
            contextHint="En tokens. Plus grand : conversations plus longues, plus de mémoire utilisée. Le serveur redémarre à l'enregistrement."
          />
        )}

        {expert && (
          <>
            <div className="grid">
              <NumberField
                label="Couches sur le GPU"
                hint="Réglé à l'import selon le fichier. 0 calcule tout sur le processeur, 99 tout sur le GPU. Certains models quantifiés ne démarrent pas sur le GPU : reviens à 0 si le serveur ne répond plus."
                value={server.gpu_layers}
                min={-1}
                max={999}
                onChange={(gpu_layers) => setServer({ gpu_layers })}
              />
              <NumberField
                label="Port"
                hint="S'il est pris, le port libre suivant est utilisé."
                value={server.port}
                min={1024}
                max={65_535}
                onChange={(port) => setServer({ port })}
              />
              <NumberField
                label="Threads"
                hint="0 laisse llama.cpp choisir."
                value={server.threads}
                min={0}
                max={256}
                onChange={(threads) => setServer({ threads })}
              />
              <NumberField
                label="Requêtes en parallèle"
                value={server.parallel}
                min={1}
                max={16}
                onChange={(parallel) => setServer({ parallel })}
              />
              <Field
                label="Cache KV"
                hint="q8_0 réduit la mémoire utilisée, surtout sur processeur."
              >
                <select
                  value={server.kv_cache_type}
                  onChange={(event) => setServer({ kv_cache_type: event.target.value })}
                >
                  <option value="f16">f16</option>
                  <option value="q8_0">q8_0</option>
                  <option value="q4_0">q4_0</option>
                </select>
              </Field>
              <NumberField
                label="Délai de démarrage"
                hint="En secondes, avant d'abandonner le chargement."
                value={server.startup_timeout_secs}
                min={10}
                max={3600}
                onChange={(startup_timeout_secs) => setServer({ startup_timeout_secs })}
              />
              <LinesField
                label="Arguments supplémentaires"
                hint="Passés tels quels à llama-server, un par ligne."
                value={server.extra_args}
                onChange={(extra_args) => setServer({ extra_args })}
              />
            </div>
            <Toggle
              checked={server.flash_attn}
              onChange={(flash_attn) => setServer({ flash_attn })}
              label="Flash attention"
              description="Option -fa. Plus rapide sur la plupart des machines."
            />
            <Toggle
              checked={server.no_repack}
              onChange={(no_repack) => setServer({ no_repack })}
              label="Désactiver le repack"
              description="Option -nr. Conseillé sur processeur x86."
            />
            <Toggle
              checked={server.lazy_mode}
              onChange={(lazy_mode) => setServer({ lazy_mode })}
              label="Mode faible mémoire"
              description="Option --lazy-mode. Laisse une partie du model sur le disque : moins de mémoire, réponses plus lentes."
            />
          </>
        )}
      </Section>
    </>
  );
}
