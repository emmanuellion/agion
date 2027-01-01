import { useEffect, useRef, useState } from "react";
import { RefreshCw, X } from "lucide-react";
import type { ApiProbe, ApiProfile, ProviderModel } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { formatNumber } from "../../lib/format";
import {
  choiceOf,
  inUse,
  matches,
  modelGroups,
  setSubagentsAllowed,
  subagentAllowed,
} from "../../lib/models";
import { shareModels } from "../../hooks/useApiModels";
import { Section, patchAgent, type TabProps } from "./fields";
import { AllowAll } from "./SubagentModels";

/** Every model of a provider, read from it, and which ones the sub-agents may use. */
export function ProviderModels({
  profile,
  ready,
  expert,
  draft,
  update,
  onChange,
}: {
  profile: ApiProfile;
  /** Its address is complete: it can be asked. */
  ready: boolean;
  onChange: (patch: Partial<ApiProfile>) => void;
} & Pick<TabProps, "draft" | "update" | "expert">) {
  const settings = profile.models ?? [];
  const [probe, setProbe] = useState<ApiProbe | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const lastAttempt = useRef(0);
  const [query, setQuery] = useState("");
  const signature = JSON.stringify([profile.base_url, profile.api_key, profile.headers]);

  useEffect(() => {
    // Refreshed by the user: the list they are looking at stays until the new one.
    const refresh = attempt !== lastAttempt.current;
    lastAttempt.current = attempt;
    if (!refresh) setProbe(null);
    setError(null);
    setLoading(ready);
    if (!ready) return;
    let cancelled = false;
    // The key and the address are typed letter by letter: ask once they settle.
    const timer = setTimeout(
      () => {
        api
          .testApiConnection(profile, refresh)
          .then(
            (result) => {
              if (cancelled) return;
              setProbe(result);
              if (refresh) shareModels(profile, result);
            },
            (cause) => !cancelled && setError(errorMessage(cause)),
          )
          .finally(() => !cancelled && setLoading(false));
      },
      refresh ? 0 : 500,
    );
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signature, ready, attempt]);

  // A conversation needs a model: the first of the list until another is picked.
  const first = probe?.models[0];
  useEffect(() => {
    if (first && !profile.model) onChange(inUse(profile, choiceOf(profile, first, probe)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [first, profile.model]);

  const group = modelGroups(draft, probe ? { [profile.id]: probe } : {}, []).find(
    (item) => item.id === profile.id,
  );
  const all = group?.models ?? [];
  const shown = all.filter((item) => matches(query, item.model));
  const typed = query.trim();
  // A provider may not publish its list, or not all of it.
  const addable =
    typed !== "" && (probe !== null || error !== null) && !all.some((item) => item.model === typed);

  /** Sets something of one model, and of the connection when it is the one in use. */
  const set = (name: string, change: Partial<ProviderModel>) => {
    const { contextWindow } = choiceOf(profile, name, probe);
    const item = {
      name,
      context_window: contextWindow ?? profile.context_window,
      ...change,
    };
    const models = settings.some((other) => other.name === name)
      ? settings.map((other) => (other.name === name ? item : other))
      : [...settings, item];
    const used = !profile.model || profile.model === name;
    onChange(
      used
        ? { ...inUse(profile, choiceOf({ ...profile, models }, name, probe)), models }
        : { models },
    );
  };
  const remove = (name: string) =>
    onChange({
      models: settings.filter((item) => item.name !== name),
      ...(profile.model === name ? { model: "" } : {}),
    });

  return (
    <Section
      title="Models"
      description="Ils sont tous dans le sélecteur de la zone de saisie. L'interrupteur dit si l'agent peut aussi s'en servir pour ses subagents."
    >
      {!ready && <p className="hint">Choisis d'abord le provider et complète son adresse.</p>}
      {ready && (
        <div className="row">
          <button
            type="button"
            className="button"
            disabled={loading}
            onClick={() => setAttempt(attempt + 1)}
          >
            <RefreshCw size={15} aria-hidden />
            Rafraîchir la liste
          </button>
          <span className="hint" role="status">
            {loading
              ? "Lecture de la liste des models."
              : probe && !error && `Models disponibles : ${probe.models.length}`}
          </span>
        </div>
      )}
      {error && <p className="form-error">Liste illisible : {error}</p>}
      {probe && !draft.agent.subagents_enabled && (
        <p className="hint">Les subagents sont coupés pour l'instant, dans la page Subagents.</p>
      )}
      {(probe || error) && (
        <input
          type="search"
          value={query}
          placeholder={probe ? "Rechercher un model" : "Nom exact du model"}
          aria-label={probe ? "Rechercher un model" : "Nom exact du model"}
          onChange={(event) => setQuery(event.target.value)}
        />
      )}
      {addable && (
        <button
          type="button"
          className="link"
          onClick={() => {
            set(typed, {});
            setQuery("");
          }}
        >
          Ajouter « {typed} » par son nom
        </button>
      )}
      {(probe || error) && group && (
        <div className="provider-models">
          {shown.length > 0 && (
            <AllowAll
              draft={draft}
              update={update}
              group={group}
              models={shown.map((item) => item.model)}
            />
          )}
          <div className="provider-models__list">
            <table>
              <thead>
                <tr>
                  <th scope="col">Model</th>
                  <th scope="col">Context</th>
                  <th scope="col">Subagents</th>
                </tr>
              </thead>
              <tbody>
                {shown.map(({ model, contextWindow }) => (
                  <tr key={model}>
                    <th scope="row">
                      {model}
                      {!probe?.models.includes(model) && (
                        <button
                          type="button"
                          className="icon-button"
                          aria-label={`Retirer ${model}`}
                          title="Retirer"
                          onClick={() => remove(model)}
                        >
                          <X size={15} aria-hidden />
                        </button>
                      )}
                    </th>
                    <td>
                      {expert ? (
                        <input
                          type="number"
                          aria-label={`Context window de ${model}, en tokens`}
                          value={contextWindow ?? profile.context_window}
                          min={2048}
                          max={2_000_000}
                          step={1000}
                          onChange={(event) =>
                            set(model, { context_window: Number(event.target.value) })
                          }
                        />
                      ) : contextWindow ? (
                        formatNumber(contextWindow)
                      ) : (
                        "Non publié"
                      )}
                    </td>
                    <td>
                      <label className="toggle">
                        <input
                          type="checkbox"
                          role="switch"
                          aria-label={`${model} pour les subagents`}
                          checked={subagentAllowed(draft, group, model)}
                          onChange={(event) =>
                            patchAgent(update, {
                              subagent_models: setSubagentsAllowed(
                                draft,
                                group,
                                [model],
                                event.target.checked,
                              ),
                            })
                          }
                        />
                        <span className="switch" aria-hidden />
                      </label>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
            {shown.length === 0 && <p className="hint">Aucun résultat.</p>}
          </div>
        </div>
      )}
    </Section>
  );
}
