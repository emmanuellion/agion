import { useState } from "react";
import type { ApiProbe, ModelCandidate, SessionModel } from "../../lib/types";
import { effortsOf, fitEffort } from "../../lib/efforts";
import {
  LOCAL,
  choiceLabel,
  modelGroups,
  sessionModel,
  withModel,
  type ModelChoice,
} from "../../lib/models";
import { Field, Toggle, type TabProps } from "./fields";

const keyOf = (item: { profile: string; model: string }) => `${item.profile} ${item.model}`;

/** An option that needs a model of its own: null, off, as long as none is picked. */
export function ModelOption({
  label,
  description,
  value,
  onChange,
  draft,
  apiModels,
  models,
}: {
  label: string;
  description: string;
  value: SessionModel | null;
  onChange: (value: SessionModel | null) => void;
  draft: TabProps["draft"];
  apiModels: Record<string, ApiProbe>;
  /** Those of this computer, when one of them may do. */
  models: ModelCandidate[];
}) {
  const [picking, setPicking] = useState(false);
  const on = value !== null || picking;
  const groups = modelGroups(draft, apiModels, models).filter(
    (group) => group.id !== LOCAL || models.length > 0,
  );
  const choices = groups.flatMap((group) => group.models);
  const pick = (choice: ModelChoice | undefined) => {
    if (!choice) return onChange(null);
    const config = withModel(draft, choice);
    onChange({
      ...sessionModel(config),
      effort: fitEffort(draft.agent.reasoning_effort, effortsOf(config, apiModels)),
    });
  };

  return (
    <>
      <Toggle
        checked={on}
        onChange={(checked) => {
          setPicking(checked);
          if (!checked) onChange(null);
        }}
        label={label}
        description={description}
      />
      {on && (
        <Field
          label="Model à utiliser"
          hint={
            value
              ? undefined
              : choices.length > 0
                ? "Choisis un model : sans lui, l'option reste désactivée."
                : "Aucun model disponible : ajoute d'abord une connexion dans Models ou Providers."
          }
        >
          <select
            value={value ? keyOf(value) : ""}
            onChange={(event) => pick(choices.find((item) => keyOf(item) === event.target.value))}
          >
            <option value="">Choisir un model</option>
            {/* Its service may not answer right now: the choice stays visible. */}
            {value && !choices.some((item) => keyOf(item) === keyOf(value)) && (
              <option value={keyOf(value)}>{value.model}</option>
            )}
            {groups.map((group) => (
              <optgroup key={group.id} label={group.name}>
                {group.models.map((item) => (
                  <option key={keyOf(item)} value={keyOf(item)}>
                    {choiceLabel(item)}
                  </option>
                ))}
              </optgroup>
            ))}
          </select>
        </Field>
      )}
    </>
  );
}
