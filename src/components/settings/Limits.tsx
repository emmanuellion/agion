import { type ReactNode } from "react";
import type { ApiProfile, Config } from "../../lib/types";
import { NumberField, Segmented, Toggle } from "./fields";

/** Steps of a local profile left at 0, as LOCAL_STEPS in config.rs. */
const LOCAL_STEPS = 100;

/** Answer length the backend picks for an API model left on automatic (output_limit). */
function remoteAutoTokens(window: number): number {
  return Math.max(
    256,
    Math.min(Math.max(Math.floor((window * 128) / 1000), 4096), Math.floor(window / 4)),
  );
}

/** Limits of an API model. Left empty, they follow the Agent tab. */
export function RemoteLimits({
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
                ? `Propre à ${whose}. Page « Réponses et limites » : ${agent.max_steps}.`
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
export function LimitsFields({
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
export function LocalLimits({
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
        onChange={(keep) => onChange({ keep_reasoning: keep, drop_reasoning: !keep })}
        label="Renvoyer le thinking au model"
        description="Déconseillé en local : un vieux thinking peut citer une instruction qui ne vaut plus (plan mode), et il empêche le serveur de réutiliser son cache."
      />
    </LimitsFields>
  );
}
