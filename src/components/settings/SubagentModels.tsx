import type { ApiProbe } from "../../lib/types";
import { agentOf, modelGroups } from "../../lib/models";
import { CustomAgents } from "./CustomAgents";
import { ModelList, allowedOf, useModelFilter } from "./ModelList";
import { Fold, Section, Toggle, patchAgent, type TabProps } from "./fields";

/** Which models the agent may hand a mission to, by connection. */
export function SubagentModels({
  draft,
  update,
  expert,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  // On this computer, a sub-agent only has the model its server runs.
  const groups = modelGroups(draft, apiModels, []).filter((group) => !agentOf(draft, group.id));
  const enabled = draft.agent.subagents_enabled;
  const count = groups.reduce((sum, group) => sum + group.models.length, 0);
  const { bar, shown, search } = useModelFilter(draft, groups);
  const visible = groups
    .map((group) => ({ group, models: shown(group) }))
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
        {enabled && count > 8 && bar()}
        {enabled && count > 0 && visible.length === 0 && <p className="hint">Aucun résultat.</p>}
        {enabled && visible.length > 0 && (
          <div className="folds">
            {visible.map(({ group, models }) => {
              const allowed = `${allowedOf(draft, group).length} sur ${group.models.length} pour les subagents`;
              return (
                <Fold
                  key={group.id}
                  title={group.name}
                  count={search ? `${models.length} trouvés, ${allowed}` : allowed}
                  open={search !== "" || groups.length === 1}
                  search={search}
                >
                  {!apiModels[group.id] && (
                    <p className="hint model-list__unread">
                      Ce service n'a pas donné sa liste : seuls les models déjà choisis sont là.
                    </p>
                  )}
                  <ModelList
                    draft={draft}
                    update={update}
                    group={group}
                    models={models}
                    counted={false}
                  />
                </Fold>
              );
            })}
          </div>
        )}
      </Section>
    </>
  );
}
