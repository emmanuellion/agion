import { useState } from "react";
import type { ApiProbe } from "../../lib/types";
import {
  choiceLabel,
  matches,
  agentOf,
  modelGroups,
  setSubagentsAllowed,
  subagentAllowed,
  type ModelGroup,
} from "../../lib/models";
import { CustomAgents } from "./CustomAgents";
import { Fold, Section, Toggle, patchAgent, type TabProps } from "./fields";

type Draft = Pick<TabProps, "draft" | "update">;

const names = (group: ModelGroup) => group.models.map((item) => item.model);

/** « 3 sur 118 autorisés » */
function allowedCount(draft: Draft["draft"], group: ModelGroup): string {
  const count = names(group).filter((model) => subagentAllowed(draft, group, model)).length;
  return `${count} sur ${group.models.length} ${count > 1 ? "autorisés" : "autorisé"}`;
}

/** Allows or removes at once the models on screen: all of them, or those a search found. */
export function AllowAll({
  draft,
  update,
  group,
  models,
  count = true,
}: Draft & { group: ModelGroup; models: string[]; count?: boolean }) {
  const searched = models.length < group.models.length;
  const set = (allowed: boolean) =>
    patchAgent(update, { subagent_models: setSubagentsAllowed(draft, group, models, allowed) });
  const all = (allowed: boolean) =>
    models.every((model) => subagentAllowed(draft, group, model) === allowed);
  return (
    <div className="allow-all">
      <span className="allow-all__count" role="status">
        {count
          ? `${allowedCount(draft, group)} pour les subagents`
          : searched && `${models.length} trouvés`}
      </span>
      <button
        type="button"
        className="button button--small"
        disabled={all(true)}
        onClick={() => set(true)}
      >
        {searched ? "Autoriser les résultats" : "Tout autoriser"}
      </button>
      <button
        type="button"
        className="button button--small"
        disabled={all(false)}
        onClick={() => set(false)}
      >
        {searched ? "Retirer les résultats" : "Tout retirer"}
      </button>
    </div>
  );
}

/** Which models the agent may hand a mission to, by connection. */
export function SubagentModels({
  draft,
  update,
  expert,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  const [query, setQuery] = useState("");
  // On this computer, a sub-agent only has the model its server runs.
  const groups = modelGroups(draft, apiModels, []).filter((group) => !agentOf(draft, group.id));
  const enabled = draft.agent.subagents_enabled;
  const count = groups.reduce((sum, group) => sum + group.models.length, 0);
  const shown = groups
    .map((group) => ({
      group,
      models: group.models.filter((item) => matches(query, choiceLabel(item), group.name)),
    }))
    .filter(({ models }) => models.length > 0);

  return (
    <>
      <Section
        title="Délégation"
        description="Pour les gros travaux, l'agent se fait aider : plusieurs missions avancent en même temps."
      >
        <Toggle
          checked={enabled}
          onChange={(subagents_enabled) => patchAgent(update, { subagents_enabled })}
          label="Subagents"
          description={`L'agent peut confier une mission à un second agent, dont il choisit le model parmi tes connexions et l'effort. Ses modifications demandent les mêmes validations.${expert ? " Proposé à partir de 32 000 tokens de context." : ""}`}
        />
      </Section>

      {enabled && (
        <CustomAgents draft={draft} update={update} expert={expert} apiModels={apiModels} />
      )}

      <Section
        title="Models des subagents"
        description="L'agent ne confie de mission qu'aux models autorisés ici."
      >
        {!enabled && <p className="hint">Active d'abord les subagents, au-dessus.</p>}
        {enabled && count === 0 && (
          <p className="hint">Aucun model : ajoute une connexion dans Models ou Providers.</p>
        )}
        {enabled && count > 8 && (
          <input
            type="search"
            value={query}
            placeholder="Rechercher un model"
            aria-label="Rechercher un model"
            onChange={(event) => setQuery(event.target.value)}
          />
        )}
        {enabled && count > 0 && shown.length === 0 && <p className="hint">Aucun résultat.</p>}
        {enabled && shown.length > 0 && (
          <div className="folds">
            {shown.map(({ group, models }) => (
              // A search opens what it found.
              <Fold
                key={group.id}
                title={group.name}
                count={allowedCount(draft, group)}
                open={query.trim() !== ""}
              >
                {models.length > 1 && (
                  <AllowAll
                    draft={draft}
                    update={update}
                    group={group}
                    models={models.map((item) => item.model)}
                    count={false}
                  />
                )}
                <div className="folds__list" role="group" aria-label={group.name}>
                  {models.map((item) => (
                    <Toggle
                      key={item.model}
                      checked={subagentAllowed(draft, group, item.model)}
                      onChange={(allowed) =>
                        patchAgent(update, {
                          subagent_models: setSubagentsAllowed(draft, group, [item.model], allowed),
                        })
                      }
                      label={choiceLabel(item)}
                    />
                  ))}
                </div>
              </Fold>
            ))}
          </div>
        )}
      </Section>
    </>
  );
}
