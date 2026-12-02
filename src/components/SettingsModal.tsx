import { useEffect, useState, type ReactNode } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  Check,
  Cpu,
  FolderOpen,
  Globe,
  Info,
  Loader2,
  Palette,
  Pencil,
  PlugZap,
  Plus,
  Server,
  Shield,
  Sparkles,
  Trash2,
  X,
} from "lucide-react";
import type {
  AgentConfig,
  ApiProfile,
  ApiProbe,
  AppInfo,
  Config,
  ModelCandidate,
  ModelConfig,
  ServerConfig,
  ServerStatus,
  SettingsTab,
  Skill,
  ToolsConfig,
} from "../types";
import { api, errorMessage } from "../api";
import { cn, formatBytes, formatNumber, modelDisplayName } from "../helpers";

interface Props {
  visible: boolean;
  config: Config;
  models: ModelCandidate[];
  appInfo: AppInfo | null;
  server: ServerStatus;
  onClose: () => void;
  onSave: (config: Config) => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onOpenServer: () => void;
}

const TABS: Array<{ id: SettingsTab; label: string; icon: typeof Cpu }> = [
  { id: "model", label: "Modèle & serveur", icon: Cpu },
  { id: "agent", label: "Agent & sécurité", icon: Shield },
  { id: "skills", label: "Skills", icon: Sparkles },
  { id: "appearance", label: "Apparence", icon: Palette },
  { id: "web", label: "Recherche web", icon: Globe },
  { id: "about", label: "À propos", icon: Info },
];

export function SettingsModal({
  visible,
  config,
  models,
  appInfo,
  server,
  onClose,
  onSave,
  onRefreshModels,
  onOpenServer,
}: Props) {
  const [draft, setDraft] = useState<Config>(config);
  const [tab, setTab] = useState<SettingsTab>("model");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [audit, setAudit] = useState("");
  const [refreshing, setRefreshing] = useState(false);
  const [probing, setProbing] = useState(false);
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [probeError, setProbeError] = useState<string | null>(null);
  const [skills, setSkills] = useState<Skill[]>([]);
  const [skillDraft, setSkillDraft] = useState<Skill | null>(null);
  const [skillError, setSkillError] = useState<string | null>(null);
  const [skillBusy, setSkillBusy] = useState(false);

  useEffect(() => {
    if (!visible) return;
    setDraft(structuredClone(config));
    setError(null);
    setProbe(null);
    setProbeError(null);
  }, [visible, config]);

  useEffect(() => {
    if (!visible || tab !== "about") return;
    void api
      .getAuditTail(80)
      .then(setAudit)
      .catch(() => setAudit(""));
  }, [visible, tab]);

  useEffect(() => {
    if (!visible || tab !== "skills") return;
    void api
      .listSkills()
      .then(setSkills)
      .catch((cause) => setSkillError(errorMessage(cause)));
  }, [visible, tab]);

  if (!visible) return null;

  const setServer = (patch: Partial<ServerConfig>) =>
    setDraft((value) => ({ ...value, server: { ...value.server, ...patch } }));
  const setAgent = (patch: Partial<AgentConfig>) =>
    setDraft((value) => ({ ...value, agent: { ...value.agent, ...patch } }));
  const setTools = (patch: Partial<ToolsConfig>) =>
    setDraft((value) => ({ ...value, tools: { ...value.tools, ...patch } }));
  const setModel = (patch: Partial<ModelConfig>) =>
    setDraft((value) => ({ ...value, model: { ...value.model, ...patch } }));
  const activeProfile =
    draft.model.profiles.find((profile) => profile.id === draft.model.active_profile) ??
    draft.model.profiles[0];
  const updateProfile = (patch: Partial<ApiProfile>) =>
    setDraft((value) => {
      let profiles = value.model.profiles;
      let active = value.model.active_profile;
      if (profiles.length === 0) {
        profiles = [
          {
            id: "default",
            name: "API par défaut",
            base_url: value.model.api_base_url,
            api_key: value.model.api_key,
            model: value.model.api_model,
          },
        ];
        active = "default";
      }
      if (!profiles.some((profile) => profile.id === active)) active = profiles[0].id;
      const next = profiles.map((profile) =>
        profile.id === active ? { ...profile, ...patch } : profile,
      );
      const selected = next.find((profile) => profile.id === active)!;
      return {
        ...value,
        model: {
          ...value.model,
          profiles: next,
          active_profile: active,
          api_base_url: selected.base_url,
          api_key: selected.api_key,
          api_model: selected.model,
        },
      };
    });
  const addProfile = () =>
    setDraft((value) => {
      const id = `api-${Date.now()}`;
      const profile: ApiProfile = {
        id,
        name: "Nouveau profil",
        base_url: value.model.profiles[0]?.base_url ?? "https://api.openai.com/v1",
        api_key: "",
        model: "",
      };
      return {
        ...value,
        model: {
          ...value.model,
          provider: "api",
          profiles: [...value.model.profiles, profile],
          active_profile: id,
          api_base_url: profile.base_url,
          api_key: "",
          api_model: "",
        },
      };
    });
  const selectProfile = (id: string) =>
    setDraft((value) => {
      const profile = value.model.profiles.find((item) => item.id === id);
      if (!profile) return value;
      return {
        ...value,
        model: {
          ...value.model,
          provider: "api",
          active_profile: id,
          api_base_url: profile.base_url,
          api_key: profile.api_key,
          api_model: profile.model,
        },
      };
    });
  const removeProfile = () =>
    setDraft((value) => {
      const remaining = value.model.profiles.filter(
        (profile) => profile.id !== value.model.active_profile,
      );
      const selected = remaining[0];
      return {
        ...value,
        model: {
          ...value.model,
          profiles: remaining,
          active_profile: selected?.id ?? "",
          api_base_url: selected?.base_url ?? "",
          api_key: selected?.api_key ?? "",
          api_model: selected?.model ?? "",
        },
      };
    });
  const testApi = async () => {
    const base = activeProfile?.base_url ?? draft.model.api_base_url;
    const key = activeProfile?.api_key ?? draft.model.api_key;
    setProbing(true);
    setProbeError(null);
    setProbe(null);
    try {
      const result = await api.testApiConnection(base, key);
      setProbe(result);
      if (!activeProfile?.model && result.models[0]) {
        updateProfile({ model: result.models[0], base_url: base, api_key: key });
      }
    } catch (cause) {
      setProbeError(errorMessage(cause));
    } finally {
      setProbing(false);
    }
  };
  const setTheme = (theme: "dark" | "light") =>
    setDraft((value) => ({ ...value, ui: { ...value.ui, theme } }));
  const setExpertMode = (expert_mode: boolean) =>
    setDraft((value) => ({ ...value, ui: { ...value.ui, expert_mode } }));
  const toggleSkill = (id: string) => {
    const enabled = draft.agent.enabled_skills;
    setAgent({
      enabled_skills: enabled.includes(id)
        ? enabled.filter((item) => item !== id)
        : [...enabled, id],
    });
  };
  const newSkill = () =>
    setSkillDraft({
      id: `skill-${Date.now().toString(36)}`,
      name: "",
      description: "",
      instructions: "",
      builtin: false,
    });
  const persistSkill = async () => {
    if (!skillDraft) return;
    setSkillBusy(true);
    setSkillError(null);
    try {
      await api.saveSkill(skillDraft);
      setSkills(await api.listSkills());
      setSkillDraft(null);
    } catch (cause) {
      setSkillError(errorMessage(cause));
    } finally {
      setSkillBusy(false);
    }
  };
  const removeSkill = async (skill: Skill) => {
    setSkillError(null);
    try {
      await api.deleteSkill(skill.id);
      setSkills(await api.listSkills());
      setAgent({
        enabled_skills: draft.agent.enabled_skills.filter((id) => id !== skill.id),
      });
    } catch (cause) {
      setSkillError(errorMessage(cause));
    }
  };

  const pickModel = async () => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Modèle GGUF", extensions: ["gguf"] }],
    });
    if (typeof picked === "string") {
      setDraft((value) => ({ ...value, model_path: picked }));
    }
  };

  const pickWorkspace = async () => {
    const picked = await open({ multiple: false, directory: true });
    if (typeof picked === "string") {
      setAgent({ workspace: picked });
    }
  };

  const save = async () => {
    setSaving(true);
    setError(null);
    try {
      await onSave(draft);
      onClose();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setSaving(false);
    }
  };

  const refreshModels = async () => {
    setRefreshing(true);
    try {
      await onRefreshModels();
    } finally {
      setRefreshing(false);
    }
  };

  const reveal = async (path: string | null | undefined) => {
    if (!path) return;
    try {
      await revealItemInDir(path);
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <div className="overlay" role="dialog" aria-modal="true">
      <div className="settings">
        <header className="settings__header">
          <div>
            <h2>Réglages</h2>
            <p>Tout reste sur cet ordinateur.</p>
          </div>
          <button type="button" className="icon-button" onClick={onClose} aria-label="Fermer">
            <X size={18} />
          </button>
        </header>

        <div className="settings__layout">
          <nav className="settings__tabs">
            {TABS.map((item) => {
              const Icon = item.icon;
              return (
                <button
                  type="button"
                  key={item.id}
                  className={cn("settings__tab", tab === item.id && "is-active")}
                  onClick={() => setTab(item.id)}
                >
                  <Icon size={16} />
                  {item.label}
                </button>
              );
            })}
          </nav>

          <div className={cn("settings__content", !draft.ui.expert_mode && "is-simple")}>
            {tab === "model" && (
              <>
                <Section
                  title="Connexion au modèle"
                  description="Un modèle local llama.cpp, ou plusieurs profils API compatibles OpenAI — chacun avec son URL, son modèle et son token."
                >
                  <div className="grid-2">
                    <Field label="Backend">
                      <select
                        value={draft.model.provider}
                        onChange={(event) =>
                          setModel({ provider: event.target.value as ModelConfig["provider"] })
                        }
                      >
                        <option value="local">Local (llama.cpp)</option>
                        <option value="api">API compatible OpenAI</option>
                      </select>
                    </Field>
                    {draft.model.provider === "api" && (
                      <Field label="Profil API">
                        <div className="inline-input">
                          <select
                            value={draft.model.active_profile}
                            onChange={(event) => selectProfile(event.target.value)}
                          >
                            {draft.model.profiles.length === 0 && (
                              <option value="">Aucun profil</option>
                            )}
                            {draft.model.profiles.map((profile) => (
                              <option key={profile.id} value={profile.id}>
                                {profile.name || profile.model || "Sans nom"}
                              </option>
                            ))}
                          </select>
                          <button type="button" className="icon-button" onClick={addProfile} title="Ajouter un profil">
                            <Plus size={15} />
                          </button>
                          {activeProfile && (
                            <button type="button" className="icon-button" onClick={removeProfile} title="Supprimer ce profil">
                              <Trash2 size={15} />
                            </button>
                          )}
                        </div>
                      </Field>
                    )}
                  </div>
                  {draft.model.provider === "api" && (
                    <>
                      <div className="provider-presets">
                        {[
                          ["OpenAI", "https://api.openai.com/v1", "gpt-4.1"],
                          ["Ollama", "http://127.0.0.1:11434/v1", "llama3.1"],
                          ["LM Studio", "http://127.0.0.1:1234/v1", "local-model"],
                          ["llama.cpp", "http://127.0.0.1:8080/v1", "local-model"],
                          ["vLLM", "http://127.0.0.1:8000/v1", "local-model"],
                        ].map(([name, base, model]) => (
                          <button
                            type="button"
                            key={name}
                            className="preset-chip"
                            onClick={() =>
                              updateProfile({
                                name,
                                base_url: base,
                                model: activeProfile?.model || model,
                              })
                            }
                          >
                            {name}
                          </button>
                        ))}
                      </div>
                      <div className="grid-2">
                        <Field label="Nom du profil">
                          <input
                            value={activeProfile?.name ?? ""}
                            placeholder="Mon serveur local"
                            onChange={(event) => updateProfile({ name: event.target.value })}
                          />
                        </Field>
                        <Field label="Modèle" hint="Découvert via /v1/models ou saisi à la main.">
                          <input
                            list="api-model-options"
                            value={activeProfile?.model ?? draft.model.api_model}
                            placeholder="gpt-4.1-mini"
                            onChange={(event) => updateProfile({ model: event.target.value })}
                          />
                          <datalist id="api-model-options">
                            {probe?.models.map((model) => (
                              <option key={model} value={model} />
                            ))}
                          </datalist>
                        </Field>
                        <Field label="URL de base" hint="Sans /chat/completions." wide>
                          <input
                            value={activeProfile?.base_url ?? draft.model.api_base_url}
                            placeholder="https://api.openai.com/v1"
                            onChange={(event) => updateProfile({ base_url: event.target.value })}
                          />
                        </Field>
                        <Field label="Token API" hint="Laisse vide pour utiliser AGION_API_KEY." wide>
                          <input
                            type="password"
                            value={activeProfile?.api_key ?? draft.model.api_key}
                            placeholder="sk-…"
                            autoComplete="off"
                            onChange={(event) => updateProfile({ api_key: event.target.value })}
                          />
                        </Field>
                      </div>
                      <div className="inline-actions">
                        <button type="button" className="button" onClick={() => void testApi()} disabled={probing}>
                          {probing ? <Loader2 size={14} className="spin" /> : <PlugZap size={14} />}
                          {probing ? "Connexion…" : "Tester la connexion"}
                        </button>
                        {probe && (
                          <span className="pill pill--running">
                            <Check size={13} /> {probe.models.length} modèle(s) · {probe.latency_ms} ms
                          </span>
                        )}
                      </div>
                      {probeError && <p className="form-error">{probeError}</p>}
                      <p className="hint">
                        Compatible OpenAI, Ollama, LM Studio, llama.cpp, vLLM et tout endpoint
                        <code> /v1/chat/completions</code>. Chaque profil garde son propre token.
                      </p>
                    </>
                  )}
                </Section>

                {draft.model.provider === "local" && (
                <>
                <Section
                  title="Modèle Olala"
                  description="Le fichier GGUF chargé par llama-server. Sur Apple Silicon, utilise le bf16 ; sur CPU, une quantification q5_k_m ou q6_k."
                >
                  <div className="path-input">
                    <input
                      value={draft.model_path ?? ""}
                      placeholder="/chemin/vers/olala.gguf"
                      onChange={(event) =>
                        setDraft((value) => ({
                          ...value,
                          model_path: event.target.value || null,
                        }))
                      }
                    />
                    <button type="button" className="button" onClick={() => void pickModel()}>
                      <FolderOpen size={15} />
                      Parcourir
                    </button>
                  </div>
                  <div className="model-list__head">
                    <span>
                      Modèles détectés ({models.length})
                      {draft.model_path && (
                        <span className="muted"> · {modelDisplayName(draft.model_path)}</span>
                      )}
                    </span>
                    <button
                      type="button"
                      className="link-button"
                      onClick={() => void refreshModels()}
                      disabled={refreshing}
                    >
                      {refreshing ? "Recherche…" : "Actualiser"}
                    </button>
                  </div>
                  <div className="model-list">
                    {models.length === 0 && (
                      <div className="model-empty">
                        Aucun .gguf détecté dans Téléchargements, Documents ou le dossier
                        Modèles d'Agion. Choisis un fichier manuellement.
                      </div>
                    )}
                    {models.map((model) => (
                      <button
                        type="button"
                        key={model.path}
                        className={cn(
                          "model-row",
                          draft.model_path === model.path && "is-active",
                        )}
                        onClick={() =>
                          setDraft((value) => ({ ...value, model_path: model.path }))
                        }
                      >
                        <span className="model-row__name">{model.name}</span>
                        <span className="model-row__meta">
                          {formatBytes(model.size)} · {model.source}
                        </span>
                        {draft.model_path === model.path && <Check size={15} />}
                      </button>
                    ))}
                  </div>
                </Section>

                <Section
                  title="Serveur llama.cpp"
                  description="Réglages passés au binaire llama-server au démarrage."
                >
                  <div className="grid-2 server-grid">
                    <Field label="Port local" hint="Un port libre voisin est choisi si occupé.">
                      <input
                        type="number"
                        value={draft.server.port}
                        min={1024}
                        max={65535}
                        onChange={(event) => setServer({ port: Number(event.target.value) })}
                      />
                    </Field>
                    <Field label="Contexte (tokens)" hint="Le modèle ne peut pas décaler son contexte.">
                      <input
                        type="number"
                        value={draft.server.ctx}
                        min={512}
                        max={262144}
                        step={1024}
                        onChange={(event) => setServer({ ctx: Number(event.target.value) })}
                      />
                    </Field>
                    <Field label="Couches GPU (-ngl)" hint="99 sur Apple Silicon, 0 pour le CPU.">
                      <input
                        type="number"
                        value={draft.server.gpu_layers}
                        min={-1}
                        max={999}
                        onChange={(event) =>
                          setServer({ gpu_layers: Number(event.target.value) })
                        }
                      />
                    </Field>
                    <Field label="Threads (-t)" hint="0 = laisse llama.cpp choisir.">
                      <input
                        type="number"
                        value={draft.server.threads}
                        min={0}
                        max={256}
                        onChange={(event) => setServer({ threads: Number(event.target.value) })}
                      />
                    </Field>
                    <Field label="Slots parallèles (-np)">
                      <input
                        type="number"
                        value={draft.server.parallel}
                        min={1}
                        max={16}
                        onChange={(event) =>
                          setServer({ parallel: Number(event.target.value) })
                        }
                      />
                    </Field>
                    <Field label="Cache KV" hint="q8_0 réduit la mémoire sur CPU.">
                      <select
                        value={draft.server.kv_cache_type}
                        onChange={(event) => setServer({ kv_cache_type: event.target.value })}
                      >
                        <option value="f16">f16 (défaut)</option>
                        <option value="q8_0">q8_0</option>
                        <option value="q4_0">q4_0</option>
                      </select>
                    </Field>
                    <Field label="Délai de démarrage (s)">
                      <input
                        type="number"
                        value={draft.server.startup_timeout_secs}
                        min={10}
                        max={3600}
                        onChange={(event) =>
                          setServer({ startup_timeout_secs: Number(event.target.value) })
                        }
                      />
                    </Field>
                    <Field label="Arguments supplémentaires" hint="Un argument par ligne." wide>
                      <textarea
                        rows={2}
                        value={draft.server.extra_args.join("\n")}
                        onChange={(event) =>
                          setServer({
                            extra_args: event.target.value
                              .split("\n")
                              .map((line) => line.trim())
                              .filter(Boolean),
                          })
                        }
                      />
                    </Field>
                  </div>

                  <div className="toggle-list advanced-toggles">
                    <Toggle
                      checked={draft.server.flash_attn}
                      onChange={(flash_attn) => setServer({ flash_attn })}
                      label="Flash attention (-fa 1)"
                      description="Recommandé pour Olala."
                    />
                    <Toggle
                      checked={draft.server.no_repack}
                      onChange={(no_repack) => setServer({ no_repack })}
                      label="Désactiver le repack (-nr)"
                      description="Recommandé sur CPU x86."
                    />
                    <Toggle
                      checked={draft.server.lazy_mode}
                      onChange={(lazy_mode) => setServer({ lazy_mode })}
                      label="Mode faible RAM (--lazy-mode)"
                      description="Lit les experts sur le disque. CPU uniquement, plus lent."
                    />
                    <Toggle
                      checked={draft.server.auto_start}
                      onChange={(auto_start) => setServer({ auto_start })}
                      label="Démarrer le serveur à l'ouverture"
                      description="Lance le LLM dès le démarrage d'Agion."
                    />
                  </div>

                  <div className="inline-actions">
                    <span className={cn("pill", `pill--${server.state}`)}>
                      <span className={cn("status-dot", `is-${server.state}`)} />
                      {server.state === "running"
                        ? `En ligne · port ${server.port}`
                        : server.state === "starting"
                          ? "Démarrage…"
                          : server.state === "error"
                            ? "Erreur"
                            : "Arrêté"}
                    </span>
                    <button type="button" className="link-button" onClick={onOpenServer}>
                      <Server size={14} />
                      Ouvrir le panneau serveur
                    </button>
                  </div>
                  <p className="hint">
                    Les changements de modèle, port ou contexte prennent effet au prochain
                    redémarrage du serveur.
                  </p>
                </Section>
                </>
                )}
              </>
            )}

            {tab === "agent" && (
              <>
                <Section
                  title="Espace de travail"
                  description="Le modèle ne peut lire et écrire que dans ce dossier, sauf autorisation explicite."
                >
                  <div className="path-input">
                    <input
                      value={draft.agent.workspace}
                      onChange={(event) => setAgent({ workspace: event.target.value })}
                    />
                    <button
                      type="button"
                      className="button"
                      onClick={() => void pickWorkspace()}
                    >
                      <FolderOpen size={15} />
                      Choisir
                    </button>
                  </div>
                </Section>

                <Section
                  title="Approbations"
                  description="Agion met l'agent en pause avant les actions sensibles."
                >
                  <p className="settings-note">
                    Ce réglage est aussi accessible directement sous la zone de saisie du chat.
                  </p>
                  <div className="mode-list">
                    {[
                      {
                        id: "auto_safe" as const,
                        title: "Sûr — recommandé",
                        desc: "Lectures et recherches automatiques. Écritures, suppressions et commandes demandent une validation.",
                      },
                      {
                        id: "always_ask" as const,
                        title: "Tout demander",
                        desc: "Chaque appel d'outil, même une simple lecture, attend ton accord.",
                      },
                      {
                        id: "auto_all" as const,
                        title: "Tout autoriser",
                        desc: "Aucune demande. À réserver à un dossier jetable et à un modèle de confiance.",
                      },
                    ].map((mode) => (
                      <button
                        type="button"
                        key={mode.id}
                        className={cn(
                          "mode-card",
                          draft.agent.approval_mode === mode.id && "is-active",
                        )}
                        onClick={() => setAgent({ approval_mode: mode.id })}
                      >
                        <span className="mode-card__check">
                          {draft.agent.approval_mode === mode.id && <Check size={14} />}
                        </span>
                        <span>
                          <span className="mode-card__title">{mode.title}</span>
                          <span className="mode-card__desc">{mode.desc}</span>
                        </span>
                      </button>
                    ))}
                  </div>

                  <div className="grid-2">
                    <Field label="Étapes maximum" hint="Nombre d'allers-retours avec les outils.">
                      <input
                        type="number"
                        value={draft.agent.max_steps}
                        min={1}
                        max={60}
                        onChange={(event) => setAgent({ max_steps: Number(event.target.value) })}
                      />
                    </Field>
                    <Field label="Température">
                      <input
                        type="number"
                        value={draft.agent.temperature}
                        min={0}
                        max={2}
                        step={0.05}
                        onChange={(event) =>
                          setAgent({ temperature: Number(event.target.value) })
                        }
                      />
                    </Field>
                    <Field label="Top-p">
                      <input
                        type="number"
                        value={draft.agent.top_p}
                        min={0.01}
                        max={1}
                        step={0.01}
                        onChange={(event) => setAgent({ top_p: Number(event.target.value) })}
                      />
                    </Field>
                    <Field label="Tokens de réponse maximum">
                      <input
                        type="number"
                        value={draft.agent.max_tokens}
                        min={64}
                        max={32768}
                        step={128}
                        onChange={(event) =>
                          setAgent({ max_tokens: Number(event.target.value) })
                        }
                      />
                    </Field>
                    <Field label="Effort de raisonnement" hint="Passé au template Olala.">
                      <select
                        value={draft.agent.reasoning_effort}
                        onChange={(event) =>
                          setAgent({
                            reasoning_effort: event.target.value as AgentConfig["reasoning_effort"],
                          })
                        }
                      >
                        <option value="none">Aucun</option>
                        <option value="low">Faible</option>
                        <option value="medium">Moyen</option>
                        <option value="high">Élevé</option>
                      </select>
                    </Field>
                  </div>

                  <div className="toggle-list">
                    <Toggle
                      checked={draft.agent.sandbox_enabled}
                      onChange={(sandbox_enabled) => setAgent({ sandbox_enabled })}
                      label="Sandbox OS du code"
                      description="macOS Seatbelt validé ; Windows AppContainer expérimental (peut être indisponible selon la version de Windows). Python et shell écrivent uniquement dans l'espace de travail, les données de l'app et les dossiers temporaires ; réseau bloqué."
                    />
                    <Toggle
                      checked={draft.agent.structured_tools}
                      onChange={(structured_tools) => setAgent({ structured_tools })}
                      label="Mode outils JSON contraint (local)"
                      description="Utilise une grammaire GBNF et un envelope JSON au lieu des tool calls natifs. Expérimental, utile avec les petits modèles locaux."
                    />
                    <Toggle
                      checked={draft.agent.python_enabled}
                      onChange={(python_enabled) => setAgent({ python_enabled })}
                      label="Exécution Python"
                      description="Runtime Python 3.12 inclus. Chaque script demande une validation (sauf en mode Tout autoriser). Python n'est pas sandboxé."
                    />
                    <Toggle
                      checked={draft.agent.shell_enabled}
                      onChange={(shell_enabled) => setAgent({ shell_enabled })}
                      label="Autoriser les commandes shell"
                      description="Ajoute l'outil run_command. Chaque commande demande une validation (sauf en mode Tout autoriser)."
                    />
                    <Field
                      label="Chemins supplémentaires autorisés"
                      hint="Un chemin absolu par ligne. Ils restent soumis aux approbations."
                      wide
                    >
                      <textarea
                        rows={2}
                        value={draft.agent.extra_allowed_paths.join("\n")}
                        placeholder="/Users/moi/Documents/git"
                        onChange={(event) =>
                          setAgent({
                            extra_allowed_paths: event.target.value
                              .split("\n")
                              .map((line) => line.trim())
                              .filter(Boolean),
                          })
                        }
                      />
                    </Field>
                    <Toggle
                      checked={draft.agent.allow_outside_workspace}
                      onChange={(allow_outside_workspace) => setAgent({ allow_outside_workspace })}
                      label="Autoriser l'accès hors de l'espace de travail"
                      description="Dangereux : le modèle peut cibler n'importe quel chemin de l'ordinateur."
                    />
                    <Toggle
                      checked={draft.agent.preserve_reasoning}
                      onChange={(preserve_reasoning) => setAgent({ preserve_reasoning })}
                      label="Conserver le raisonnement dans l'historique"
                      description="Meilleure continuité, mais consomme plus de contexte."
                    />
                  </div>
                </Section>
              </>
            )}

            {tab === "appearance" && (
              <>
              <Section
                title="Thème"
                description="Choisis l'apparence de l'interface. Le changement est enregistré et s'applique dès l'enregistrement."
              >
                <div className="theme-options">
                  {([
                    { id: "dark", label: "Sombre", description: "Confortable le soir, accent chaud." },
                    { id: "light", label: "Clair", description: "Plus lumineux, accent terre cuite." },
                  ] as const).map((option) => (
                    <button
                      type="button"
                      key={option.id}
                      className={cn(
                        "theme-card",
                        draft.ui.theme === option.id && "is-active",
                      )}
                      onClick={() => setTheme(option.id)}
                    >
                      <span className={cn("theme-card__preview", `is-${option.id}`)}>
                        <span className="theme-card__preview-side" />
                        <span className="theme-card__preview-main">
                          <i />
                          <i />
                          <i className="is-accent" />
                        </span>
                      </span>
                      <span className="theme-card__text">
                        <span className="theme-card__label">{option.label}</span>
                        <span className="theme-card__desc">{option.description}</span>
                      </span>
                      {draft.ui.theme === option.id && <Check size={16} />}
                    </button>
                  ))}
                </div>
              </Section>
              <Section
                title="Niveau de l'interface"
                description="Le mode simple masque les réglages techniques. Le mode expert les affiche."
              >
                <div className="toggle-list">
                  <Toggle
                    checked={draft.ui.expert_mode}
                    onChange={setExpertMode}
                    label="Mode expert"
                    description="Serveur, GPU, cache KV, arguments avancés et détails des outils."
                  />
                </div>
              </Section>
              </>
            )}

            {tab === "skills" && (
              <Section
                title="Skills"
                description="Des compétences réutilisables injectées dans le prompt : style, méthode, vérifications. Active celles qui correspondent à ta tâche."
              >
                <div className="skills-toolbar">
                  <span className="muted">
                    {draft.agent.enabled_skills.length} active(s) sur {skills.length}
                  </span>
                  <button type="button" className="button" onClick={newSkill}>
                    <Plus size={14} /> Nouveau skill
                  </button>
                </div>
                {skillDraft && (
                  <div className="skill-editor">
                    <div className="grid-2">
                      <Field label="Nom">
                        <input
                          value={skillDraft.name}
                          placeholder="Ex. Rédaction formelle"
                          onChange={(event) =>
                            setSkillDraft({ ...skillDraft, name: event.target.value })
                          }
                        />
                      </Field>
                      <Field label="Description">
                        <input
                          value={skillDraft.description}
                          placeholder="Quand l'utiliser"
                          onChange={(event) =>
                            setSkillDraft({ ...skillDraft, description: event.target.value })
                          }
                        />
                      </Field>
                    </div>
                    <Field label="Instructions" hint="Ce texte est ajouté au prompt quand le skill est actif." wide>
                      <textarea
                        rows={7}
                        value={skillDraft.instructions}
                        placeholder="Méthode, ton, format attendu, vérifications…"
                        onChange={(event) =>
                          setSkillDraft({ ...skillDraft, instructions: event.target.value })
                        }
                      />
                    </Field>
                    {skillError && <p className="form-error">{skillError}</p>}
                    <div className="inline-actions">
                      <button type="button" className="button primary" onClick={() => void persistSkill()} disabled={skillBusy}>
                        {skillBusy ? <Loader2 size={14} className="spin" /> : <Check size={14} />}
                        Enregistrer
                      </button>
                      <button type="button" className="button ghost" onClick={() => setSkillDraft(null)}>
                        Annuler
                      </button>
                    </div>
                  </div>
                )}
                <div className="skill-list">
                  {skills.map((skill) => {
                    const enabled = draft.agent.enabled_skills.includes(skill.id);
                    return (
                      <article className={cn("skill-card", enabled && "is-active")} key={skill.id}>
                        <div className="skill-card__head">
                          <div>
                            <strong>{skill.name}</strong>
                            {skill.builtin && <span className="badge">intégré</span>}
                          </div>
                          <button
                            type="button"
                            className={cn("switch", enabled && "is-on")}
                            onClick={() => toggleSkill(skill.id)}
                            aria-label={enabled ? "Désactiver" : "Activer"}
                            aria-pressed={enabled}
                          />
                        </div>
                        <p>{skill.description}</p>
                        <div className="skill-card__actions">
                          <button type="button" className="link-button" onClick={() => setSkillDraft({ ...skill })}>
                            <Pencil size={12} /> Modifier
                          </button>
                          {!skill.builtin && (
                            <button type="button" className="link-button danger" onClick={() => void removeSkill(skill)}>
                              <Trash2 size={12} /> Supprimer
                            </button>
                          )}
                        </div>
                      </article>
                    );
                  })}
                </div>
                {!skillDraft && skillError && <p className="form-error">{skillError}</p>}
              </Section>
            )}

            {tab === "web" && (
              <Section
                title="Outils web"
                description="Agion peut chercher sur Internet et lire des pages. Les résultats sont traités comme des données non fiables."
              >
                <div className="grid-2">
                  <Field label="Fournisseur de recherche">
                    <select
                      value={draft.tools.web_provider}
                      onChange={(event) =>
                        setTools({
                          web_provider: event.target.value as ToolsConfig["web_provider"],
                        })
                      }
                    >
                      <option value="duckduckgo">DuckDuckGo (sans clé)</option>
                      <option value="brave">Brave Search API</option>
                      <option value="tavily">Tavily</option>
                      <option value="searxng">SearXNG (auto-hébergé)</option>
                    </select>
                  </Field>
                  <Field label="Résultats maximum">
                    <input
                      type="number"
                      value={draft.tools.max_results}
                      min={1}
                      max={10}
                      onChange={(event) =>
                        setTools({ max_results: Number(event.target.value) })
                      }
                    />
                  </Field>
                  {draft.tools.web_provider === "brave" && (
                    <Field label="Clé API Brave" wide>
                      <input
                        type="password"
                        value={draft.tools.brave_api_key}
                        onChange={(event) => setTools({ brave_api_key: event.target.value })}
                        placeholder="BSA…"
                      />
                    </Field>
                  )}
                  {draft.tools.web_provider === "tavily" && (
                    <Field label="Clé API Tavily" wide>
                      <input
                        type="password"
                        value={draft.tools.tavily_api_key}
                        onChange={(event) => setTools({ tavily_api_key: event.target.value })}
                        placeholder="tvly-…"
                      />
                    </Field>
                  )}
                  {draft.tools.web_provider === "searxng" && (
                    <Field label="URL SearXNG" hint="Ex. http://localhost:8080" wide>
                      <input
                        value={draft.tools.searxng_url}
                        onChange={(event) => setTools({ searxng_url: event.target.value })}
                        placeholder="https://searx.example.org"
                      />
                    </Field>
                  )}
                </div>
                <Field
                  label="Domaines autorisés"
                  hint="Un domaine par ligne ; vide = tous. Les sous-domaines sont inclus."
                  wide
                >
                  <textarea
                    rows={3}
                    value={draft.tools.allowed_domains.join("\n")}
                    placeholder="exemple.org\napi.exemple.org"
                    onChange={(event) =>
                      setTools({
                        allowed_domains: event.target.value
                          .split("\n")
                          .map((line) => line.trim())
                          .filter(Boolean),
                      })
                    }
                  />
                </Field>
                <div className="toggle-list">
                  <Toggle
                    checked={draft.tools.search_enabled}
                    onChange={(search_enabled) => setTools({ search_enabled })}
                    label="Activer web_search"
                    description="Recherche des pages à partir d'une requête."
                  />
                  <Toggle
                    checked={draft.tools.fetch_enabled}
                    onChange={(fetch_enabled) => setTools({ fetch_enabled })}
                    label="Activer fetch_url"
                    description="Lit le texte d'une page. Les adresses locales et privées sont refusées."
                  />
                </div>
                <p className="hint">
                  Les clés API sont stockées dans le fichier de configuration local, avec des
                  permissions limitées à ton compte utilisateur.
                </p>
              </Section>
            )}

            {tab === "about" && (
              <>
                <Section
                  title="Agion"
                  description="Assistant local propulsé par Olala 7A1B via llama.cpp."
                >
                  <div className="info-grid">
                    <InfoRow label="Version" value={appInfo?.version ?? "—"} />
                    <InfoRow label="Système" value={`${appInfo?.os ?? ""} ${appInfo?.arch ?? ""}`} />
                    <InfoRow
                      label="Modèle"
                      value={modelDisplayName(appInfo?.model_path)}
                    />
                    <InfoRow label="Sessions" value={formatNumber(appInfo?.session_count ?? 0)} />
                    <InfoRow
                      label="Contexte"
                      value={`${formatNumber(config.server.ctx)} tokens`}
                    />
                  </div>
                  <div className="path-list">
                    <PathRow
                      label="Données"
                      value={appInfo?.data_dir}
                      onReveal={() => void reveal(appInfo?.data_dir)}
                    />
                    <PathRow
                      label="Espace de travail"
                      value={appInfo?.workspace}
                      onReveal={() => void reveal(appInfo?.workspace)}
                    />
                    <PathRow
                      label="Modèles"
                      value={appInfo?.models_dir}
                      onReveal={() => void reveal(appInfo?.models_dir)}
                    />
                    <PathRow
                      label="Journaux"
                      value={appInfo?.logs_dir}
                      onReveal={() => void reveal(appInfo?.logs_dir)}
                    />
                    <PathRow
                      label="Binaire llama-server"
                      value={appInfo?.server_binary}
                      onReveal={() => void reveal(appInfo?.server_binary)}
                    />
                  </div>
                </Section>

                <Section
                  title="Journal d'audit"
                  description="Chaque outil exécuté et chaque décision d'approbation sont consignés localement."
                >
                  <pre className="audit-log">
                    {audit || "Aucune entrée pour le moment."}
                  </pre>
                  <button
                    type="button"
                    className="link-button"
                    onClick={() => void reveal(appInfo?.audit_log)}
                  >
                    <FolderOpen size={14} />
                    Afficher le fichier d'audit
                  </button>
                </Section>
              </>
            )}
          </div>
        </div>

        <footer className="settings__footer">
          <div className="settings__error">{error}</div>
          <button type="button" className="button ghost" onClick={onClose}>
            Annuler
          </button>
          <button
            type="button"
            className="button primary"
            onClick={() => void save()}
            disabled={saving}
          >
            {saving && <Loader2 size={15} className="spin" />}
            Enregistrer
          </button>
        </footer>
      </div>
    </div>
  );
}

function Section({
  title,
  description,
  children,
}: {
  title: string;
  description?: string;
  children: ReactNode;
}) {
  return (
    <section className="settings-section">
      <div className="settings-section__head">
        <h3>{title}</h3>
        {description && <p>{description}</p>}
      </div>
      <div className="settings-section__body">{children}</div>
    </section>
  );
}

function Field({
  label,
  hint,
  wide,
  children,
}: {
  label: string;
  hint?: string;
  wide?: boolean;
  children: ReactNode;
}) {
  return (
    <label className={cn("field", wide && "field--wide")}>
      <span className="field__label">{label}</span>
      {children}
      {hint && <span className="field__hint">{hint}</span>}
    </label>
  );
}

function Toggle({
  checked,
  onChange,
  label,
  description,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: string;
  description?: string;
}) {
  return (
    <label className="toggle">
      <span className="toggle__text">
        <span className="toggle__label">{label}</span>
        {description && <span className="toggle__desc">{description}</span>}
      </span>
      <input
        type="checkbox"
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      />
      <span className="toggle__track" aria-hidden="true">
        <span className="toggle__thumb" />
      </span>
    </label>
  );
}

function InfoRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="info-row">
      <span>{label}</span>
      <strong>{value}</strong>
    </div>
  );
}

function PathRow({
  label,
  value,
  onReveal,
}: {
  label: string;
  value: string | null | undefined;
  onReveal: () => void;
}) {
  return (
    <div className="path-row">
      <span>{label}</span>
      <code title={value ?? ""}>{value ?? "—"}</code>
      {value && (
        <button type="button" className="icon-button small" onClick={onReveal} title="Afficher">
          <FolderOpen size={14} />
        </button>
      )}
    </div>
  );
}
