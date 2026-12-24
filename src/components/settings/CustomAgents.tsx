import { Plus, Trash2 } from "lucide-react";
import type { ApiProbe, CustomAgent } from "../../lib/types";
import { EFFORTS } from "../../lib/efforts";
import { choiceLabel, isClaudeCode, modelGroups, subagentAllowed } from "../../lib/models";
import { Field, Section, Toggle, patchAgent, type TabProps } from "./fields";

const keyOf = (item: { profile: string; model: string }) => `${item.profile} ${item.model}`;

/** Sub-agents with a role of their own, which the agent picks by name. */
export function CustomAgents({
  draft,
  update,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  const agents = draft.agent.custom_agents;
  const set = (custom_agents: CustomAgent[]) => patchAgent(update, { custom_agents });
  const groups = modelGroups(draft, apiModels, [])
    .filter((group) => !isClaudeCode(draft, group.id))
    .map((group) => ({
      ...group,
      models: group.models.filter((item) => subagentAllowed(draft, group, item.model)),
    }))
    .filter((group) => group.models.length > 0);
  const choices = groups.flatMap((group) => group.models);

  return (
    <Section
      title="Subagents personnalisés"
      description="Des rôles que tu prépares : relire, tester, documenter… L'agent choisit celui dont la description convient à la mission, ou celui que tu nommes dans ton message."
    >
      {agents.map((agent, index) => {
        const change = (patch: Partial<CustomAgent>) =>
          set(agents.map((item, at) => (at === index ? { ...item, ...patch } : item)));
        const known = !agent.model || choices.some((item) => keyOf(item) === keyOf(agent));
        return (
          <div
            className="editor"
            key={index}
            role="group"
            aria-label={agent.name || `Subagent ${index + 1}`}
          >
            <div className="grid">
              <Field label="Nom">
                <input
                  value={agent.name}
                  placeholder="relecteur"
                  spellCheck={false}
                  onChange={(event) => change({ name: event.target.value })}
                />
              </Field>
              <Field label="Quand l'utiliser" hint="Lu par l'agent pour choisir.">
                <input
                  value={agent.description}
                  placeholder="Relire un changement avant de conclure"
                  onChange={(event) => change({ description: event.target.value })}
                />
              </Field>
            </div>
            <Field
              label="Consignes"
              hint="Son rôle et sa façon de travailler, rappelés à chaque mission."
            >
              <textarea
                rows={4}
                value={agent.prompt}
                placeholder="Tu relis du code. Cherche les bugs et les cas oubliés, pas le style."
                onChange={(event) => change({ prompt: event.target.value })}
              />
            </Field>
            <div className="grid">
              <Field label="Model">
                <select
                  value={agent.model ? keyOf(agent) : ""}
                  onChange={(event) => {
                    const pick = choices.find((item) => keyOf(item) === event.target.value);
                    change({ profile: pick?.profile ?? "", model: pick?.model ?? "" });
                  }}
                >
                  <option value="">Au choix de l'agent</option>
                  {!known && <option value={keyOf(agent)}>{agent.model} (indisponible)</option>}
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
              <Field label="Effort">
                <select
                  value={agent.effort}
                  onChange={(event) =>
                    change({ effort: event.target.value as CustomAgent["effort"] })
                  }
                >
                  <option value="">Au choix de l'agent</option>
                  {EFFORTS.map((effort) => (
                    <option key={effort.id} value={effort.id}>
                      {effort.label}
                    </option>
                  ))}
                </select>
              </Field>
            </div>
            <Toggle
              checked={agent.write}
              onChange={(write) => change({ write })}
              label="Peut modifier"
              description="Fichiers et commandes, avec les mêmes validations que l'agent. Sinon, il ne fait que lire."
            />
            <div className="row">
              <button
                type="button"
                className="button button--quiet-danger"
                onClick={() => set(agents.filter((_, at) => at !== index))}
              >
                <Trash2 size={15} aria-hidden />
                Supprimer
              </button>
            </div>
          </div>
        );
      })}
      <button
        type="button"
        className="button"
        onClick={() =>
          set([
            ...agents,
            {
              name: "",
              description: "",
              prompt: "",
              profile: "",
              model: "",
              effort: "",
              write: false,
            },
          ])
        }
      >
        <Plus size={15} aria-hidden />
        Ajouter un subagent
      </button>
    </Section>
  );
}
