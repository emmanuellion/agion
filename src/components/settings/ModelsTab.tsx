import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Check, Plus, Trash2 } from "lucide-react";
import type { ApiProbe, ApiProfile, ModelCandidate, ServerConfig } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn, formatBytes, modelDisplayName } from "../../lib/format";
import { Field, LinesField, NumberField, Section, Toggle, type TabProps } from "./fields";

/** Known services. Picking one fills the technical fields of a profile. */
const PRESETS: Array<Partial<ApiProfile> & { name: string; base_url: string }> = [
  {
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    model: "deepseek-flash",
    context_window: 1_000_000,
    keep_reasoning: true,
  },
  { name: "OpenAI", base_url: "https://api.openai.com/v1" },
  { name: "OpenRouter", base_url: "https://openrouter.ai/api/v1" },
  { name: "Mistral", base_url: "https://api.mistral.ai/v1" },
  { name: "Ollama", base_url: "http://127.0.0.1:11434/v1", context_window: 32_000 },
  { name: "LM Studio", base_url: "http://127.0.0.1:1234/v1", context_window: 32_000 },
  { name: "llama.cpp", base_url: "http://127.0.0.1:8080/v1", context_window: 32_000 },
  { name: "vLLM", base_url: "http://127.0.0.1:8000/v1", context_window: 32_000 },
];

const BLANK: ApiProfile = {
  id: "",
  name: "Nouvelle API",
  base_url: "",
  api_key: "",
  model: "",
  context_window: 128_000,
  keep_reasoning: false,
};

interface Props extends TabProps {
  models: ModelCandidate[];
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}

export function ModelsTab({ draft, update, expert, models, onRefreshModels, onOpenServer }: Props) {
  const { provider, profiles, active_profile } = draft.model;
  const current = provider === "api" ? profiles.find((item) => item.id === active_profile) : null;

  const setModel = (patch: Partial<typeof draft.model>) =>
    update((config) => ({ ...config, model: { ...config.model, ...patch } }));
  const add = () => {
    const id = `api-${Date.now().toString(36)}`;
    setModel({ provider: "api", profiles: [...profiles, { ...BLANK, id }], active_profile: id });
  };

  return (
    <>
      <Section
        title="Modèle utilisé"
        description="Le modèle sélectionné répond dans le chat. Enregistres-en plusieurs pour passer de l'un à l'autre sous la zone de saisie."
      >
        <ul className="choices">
          <li>
            <button
              type="button"
              className={cn("choice", provider === "local" && "is-selected")}
              onClick={() => setModel({ provider: "local" })}
            >
              <span className="choice__name">
                {draft.model_path ? modelDisplayName(draft.model_path) : "Modèle local"}
              </span>
              <span className="choice__meta">Sur cet ordinateur</span>
              {provider === "local" && <Check size={14} aria-hidden />}
            </button>
          </li>
          {profiles.map((profile) => (
            <li key={profile.id}>
              <button
                type="button"
                className={cn("choice", profile.id === current?.id && "is-selected")}
                onClick={() => setModel({ provider: "api", active_profile: profile.id })}
              >
                <span className="choice__name">{profile.name}</span>
                <span className="choice__meta">{profile.model || "Modèle à choisir"}</span>
                {profile.id === current?.id && <Check size={14} aria-hidden />}
              </button>
            </li>
          ))}
        </ul>
        <button type="button" className="button" onClick={add}>
          <Plus size={14} aria-hidden />
          Connecter une API
        </button>
      </Section>

      {current ? (
        <ApiProfileForm
          key={current.id}
          profile={current}
          onChange={(patch) =>
            setModel({
              profiles: profiles.map((item) =>
                item.id === current.id ? { ...item, ...patch } : item,
              ),
            })
          }
          onRemove={() => {
            const rest = profiles.filter((item) => item.id !== current.id);
            setModel({
              profiles: rest,
              active_profile: rest[0]?.id ?? "",
              provider: rest.length > 0 ? "api" : "local",
            });
          }}
        />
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
    </>
  );
}

function ApiProfileForm({
  profile,
  onChange,
  onRemove,
}: {
  profile: ApiProfile;
  onChange: (patch: Partial<ApiProfile>) => void;
  onRemove: () => void;
}) {
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [probing, setProbing] = useState(false);
  const service = PRESETS.find((preset) => preset.base_url === profile.base_url);

  const pickService = (name: string) => {
    const preset = PRESETS.find((item) => item.name === name);
    if (!preset) return;
    // The profile keeps a name the user typed, and takes the service name otherwise.
    const renamed = profile.name === BLANK.name || PRESETS.some((item) => item.name === profile.name);
    onChange({
      ...preset,
      name: renamed ? preset.name : profile.name,
      model: preset.model ?? "",
      keep_reasoning: preset.keep_reasoning ?? false,
    });
    setProbe(null);
    setProbeError(null);
  };

  const test = async () => {
    setProbing(true);
    setProbe(null);
    setProbeError(null);
    try {
      const result = await api.testApiConnection(profile.base_url, profile.api_key);
      setProbe(result);
      if (!profile.model && result.models[0]) onChange({ model: result.models[0] });
    } catch (cause) {
      setProbeError(errorMessage(cause));
    } finally {
      setProbing(false);
    }
  };

  return (
    <Section
      title={`Connexion à ${profile.name}`}
      description="Choisis le service, colle ta clé, puis teste la connexion pour récupérer la liste des modèles."
    >
      <div className="grid">
        <Field label="Service">
          <select value={service?.name ?? ""} onChange={(event) => pickService(event.target.value)}>
            <option value="">Autre service compatible OpenAI</option>
            {PRESETS.map((preset) => (
              <option key={preset.name}>{preset.name}</option>
            ))}
          </select>
        </Field>
        <Field label="Nom affiché">
          <input value={profile.name} onChange={(event) => onChange({ name: event.target.value })} />
        </Field>
        <Field
          label="Clé d'API"
          hint="Enregistrée dans le fichier de réglages de cet ordinateur. Vide : la variable AGION_API_KEY est utilisée."
          wide
        >
          <input
            type="password"
            value={profile.api_key}
            placeholder="sk-…"
            autoComplete="off"
            onChange={(event) => onChange({ api_key: event.target.value })}
          />
        </Field>
        <Field
          label="Adresse de l'API"
          hint="L'adresse de base du service, sans /chat/completions."
          wide
        >
          <input
            value={profile.base_url}
            placeholder="https://api.exemple.com/v1"
            spellCheck={false}
            onChange={(event) => onChange({ base_url: event.target.value })}
          />
        </Field>
        <Field label="Modèle" hint="Teste la connexion pour obtenir la liste.">
          <input
            list="api-models"
            value={profile.model}
            spellCheck={false}
            onChange={(event) => onChange({ model: event.target.value })}
          />
          <datalist id="api-models">
            {probe?.models.map((model) => <option key={model} value={model} />)}
          </datalist>
        </Field>
        <NumberField
          label="Fenêtre de contexte"
          hint="En tokens. Sert à décider quand résumer la conversation."
          value={profile.context_window}
          min={2048}
          max={2_000_000}
          step={1000}
          onChange={(context_window) => onChange({ context_window })}
        />
      </div>
      <Toggle
        checked={profile.keep_reasoning}
        onChange={(keep_reasoning) => onChange({ keep_reasoning })}
        label="Renvoyer la réflexion au modèle"
        description="Certains services, dont DeepSeek, refusent une conversation avec outils si le modèle ne retrouve pas ses réflexions précédentes."
      />
      <div className="row">
        <button
          type="button"
          className="button"
          onClick={() => void test()}
          disabled={probing || !profile.base_url.trim()}
        >
          {probing ? "Test en cours" : "Tester la connexion"}
        </button>
        {probe && (
          <span className="row__ok">
            Connexion réussie en {probe.latency_ms} ms, {probe.models.length} modèles disponibles.
          </span>
        )}
        <span className="row__spacer" />
        <button type="button" className="button button--quiet-danger" onClick={onRemove}>
          <Trash2 size={13} aria-hidden />
          Supprimer cette connexion
        </button>
      </div>
      {probeError && <p className="form-error">{probeError}</p>}
    </Section>
  );
}

function LocalModel({ draft, update, expert, models, onRefreshModels, onOpenServer }: Props) {
  const [refreshing, setRefreshing] = useState(false);
  const server = draft.server;
  const setPath = (model_path: string | null) => update((config) => ({ ...config, model_path }));
  const setServer = (patch: Partial<ServerConfig>) =>
    update((config) => ({ ...config, server: { ...config.server, ...patch } }));

  const browse = async () => {
    const picked = await open({
      multiple: false,
      filters: [{ name: "Modèle GGUF", extensions: ["gguf"] }],
    });
    if (typeof picked === "string") setPath(picked);
  };
  const refresh = async () => {
    setRefreshing(true);
    await onRefreshModels().finally(() => setRefreshing(false));
  };

  return (
    <>
      <Section
        title="Fichier du modèle"
        description="Un fichier .gguf. Sur Apple Silicon, préfère la version bf16. Sur processeur seul, une version quantifiée (q5_k_m ou q6_k)."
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
            placeholder="/chemin/vers/modele.gguf"
            aria-label="Chemin du modèle"
            spellCheck={false}
            onChange={(event) => setPath(event.target.value || null)}
          />
          <button type="button" className="button" onClick={() => void browse()}>
            Parcourir
          </button>
        </div>
        <p className="hint">
          {models.length === 0 &&
            "Aucun .gguf trouvé dans Téléchargements, Bureau, Documents ou le dossier de modèles d'Agion. "}
          <button type="button" className="link" onClick={() => void refresh()} disabled={refreshing}>
            {refreshing ? "Recherche en cours" : "Chercher à nouveau"}
          </button>
        </p>
      </Section>

      <Section
        title="Serveur local"
        description="Ces paramètres sont lus au démarrage du serveur. Redémarre-le après un changement."
      >
        <div className="grid">
          <NumberField
            label="Contexte"
            hint="En tokens. Plus grand : conversations plus longues, plus de mémoire utilisée."
            value={server.ctx}
            min={512}
            max={262_144}
            step={1024}
            onChange={(ctx) => setServer({ ctx })}
          />
          <NumberField
            label="Couches sur le GPU"
            hint="99 sur Apple Silicon, 0 pour tout calculer sur le processeur."
            value={server.gpu_layers}
            min={-1}
            max={999}
            onChange={(gpu_layers) => setServer({ gpu_layers })}
          />
        </div>
        <Toggle
          checked={server.auto_start}
          onChange={(auto_start) => setServer({ auto_start })}
          label="Démarrer le serveur à l'ouverture d'Agion"
        />
        <button type="button" className="link" onClick={onOpenServer}>
          Voir l'état et le journal du serveur
        </button>

        {expert && (
          <>
            <div className="grid">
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
              <Field label="Cache KV" hint="q8_0 réduit la mémoire utilisée, surtout sur processeur.">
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
              description="Option --lazy-mode. Laisse une partie du modèle sur le disque : moins de mémoire, réponses plus lentes."
            />
          </>
        )}
      </Section>
    </>
  );
}
