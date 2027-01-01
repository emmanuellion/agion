import { useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { ApiProbe, ApiProfile } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { choiceOf, inUse, isLocalUrl, keepsReasoning } from "../../lib/models";
import { Select } from "../ui/Select";
import { Field, NumberField, Section, Toggle, type TabProps } from "./fields";
import { pairsText, parsePairs } from "./McpServerForm";
import { ProviderModels } from "./ProviderModels";
import {
  BLANK,
  BLANK_PROVIDER,
  PRESETS,
  host,
  incomplete,
  serviceAt,
  type Service,
} from "../../lib/services";
import { LocalLimits, RemoteLimits } from "./Limits";

/** One connection to an API: service, key, model and limits. */
export function ApiProfileForm({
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
      drop_reasoning: false,
      headers: preset.headers ?? {},
      messages_api: false,
      responses_api: false,
      // What was set at another provider has other names here.
      ...(provider ? { models: [] } : {}),
    });
    // So do the models allowed to the sub-agents.
    update((config) => ({
      ...config,
      agent: {
        ...config.agent,
        subagent_models: config.agent.subagent_models.filter((rule) => rule.profile !== profile.id),
      },
    }));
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
        <Field label={provider ? "Provider" : "Service"}>
          <Select
            value={services.find((item) => item === service)?.name ?? ""}
            options={[
              {
                id: "",
                label: provider
                  ? "Autre provider compatible OpenAI"
                  : "Autre service compatible OpenAI",
              },
              ...services.map(({ name }) => ({ id: name, label: name })),
            ]}
            onChange={pickService}
          />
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
          >
            <input
              value={profile.base_url}
              placeholder="http://127.0.0.1:8080/v1"
              spellCheck={false}
              onChange={(event) => onChange({ base_url: event.target.value })}
            />
          </Field>
        )}
        <Field
          label="API key"
          hint={
            <>
              {expert && "Vide : la variable d'environnement AGION_API_KEY est utilisée. "}
              {keyHint}
            </>
          }
        >
          <input
            type="password"
            value={profile.api_key}
            placeholder={onThisComputer ? "Pas de clé" : "sk-…"}
            autoComplete="off"
            onChange={(event) => onChange({ api_key: event.target.value })}
          />
        </Field>
        {/* The mark of vault.rs: the key could not be opened. */}
        {profile.api_key?.startsWith("agion-enc:") && (
          <p className="form-error" role="alert">
            Agion n'a pas pu ouvrir cette clé. Redémarre-le et accepte la demande de l'ordinateur
            s'il en fait une, ou saisis la clé à nouveau.
          </p>
        )}
        <HeadersField
          key={service?.name ?? ""}
          service={service}
          headers={profile.headers ?? {}}
          expert={expert}
          onChange={(headers) => onChange({ headers })}
        />

        {provider && (
          <ConnectionTest
            // What it said holds for the connection it tried.
            key={JSON.stringify([profile.base_url, profile.api_key, profile.headers])}
            profile={profile}
          />
        )}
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

            <Field
              label="Model"
              hint={listed ? undefined : "Vérifie la connexion pour voir la liste des models."}
            >
              {listed ? (
                <Select
                  value={profile.model}
                  options={listed.map((id) => ({ id, label: id }))}
                  onChange={pickModel}
                />
              ) : (
                <input
                  value={profile.model}
                  placeholder="nom-du-modele"
                  spellCheck={false}
                  onChange={(event) =>
                    onChange({
                      model: event.target.value,
                      messages_api: false,
                      responses_api: false,
                    })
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
              checked={keepsReasoning(profile, draft.agent)}
              onChange={(keep) => onChange({ keep_reasoning: keep, drop_reasoning: !keep })}
              label="Renvoyer le thinking au model"
              description="Activé d'office pour les models DeepSeek : sans leur thinking précédent, ils tournent en rond, ou le service refuse la conversation."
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

/** Has the model in use of a provider answer, which also proves the key. */
function ConnectionTest({ profile }: { profile: ApiProfile }) {
  const [testing, setTesting] = useState(false);
  const [result, setResult] = useState<{ model: string; ms: number } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const test = async () => {
    setTesting(true);
    setResult(null);
    setError(null);
    try {
      let tried = profile;
      if (!profile.model) {
        // Its list may not be read yet: the first model of it does.
        const probe = await api.testApiConnection(profile);
        if (!probe.models[0]) throw "Ajoute d'abord un model par son nom, plus bas.";
        tried = { ...profile, ...inUse(profile, choiceOf(profile, probe.models[0], probe)) };
      }
      setResult({ model: tried.model, ms: await api.testApiModel(tried) });
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setTesting(false);
    }
  };

  return (
    <div className="field field--wide">
      <div className="row">
        <button
          type="button"
          className="button"
          onClick={() => void test()}
          disabled={testing || !profile.base_url.trim() || incomplete(profile.base_url)}
        >
          {testing ? "Test en cours" : "Tester la connexion"}
        </button>
        <span className="row__ok" role="status">
          {result && `Connexion réussie : ${result.model} a répondu en ${result.ms} ms.`}
        </span>
      </div>
      {error && (
        <p className="form-error" role="alert">
          {error}
        </p>
      )}
      <span className="hint">Envoie un court message au model : quelques tokens.</span>
    </div>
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
