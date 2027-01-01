import { EFFORTS, effortsOf, fitEffort } from "../../lib/efforts";
import type { ApiProbe } from "../../lib/types";
import { Select } from "../ui/Select";
import {
  Field,
  NumberField,
  Section,
  Segmented,
  Toggle,
  patchAgent,
  type TabProps,
} from "./fields";
import { ModelOption } from "./ModelOption";

/** How the model answers, and what is checked before it hands its work back. */
export function AgentTab({
  draft,
  update,
  expert,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  const agent = draft.agent;
  const levels = effortsOf(draft, apiModels);
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);

  return (
    <>
      {levels.length > 0 && (
        <Section>
          <Field
            label="Effort"
            hint="Un effort plus élevé améliore les tâches complexes et ralentit les réponses. Ce choix vaut pour les nouvelles conversations : chacune garde ensuite le sien, sous sa zone de saisie."
          >
            <Select
              value={fitEffort(agent.reasoning_effort, levels)}
              options={EFFORTS.filter((item) => levels.includes(item.id))}
              onChange={(reasoning_effort) => set({ reasoning_effort })}
            />
          </Field>
        </Section>
      )}

      <Section
        title="Vérification"
        description="Ce qui est contrôlé avant que l'agent te rende son travail."
      >
        <Toggle
          label="Contrôler la réponse de l'agent"
          description="Quand il écrit « les tests passent » et que la conversation ne le montre pas, Agion le lui renvoie une fois. Si le doute reste, une ligne le dit sous la réponse. Après un long travail avec un model en ligne, il compare aussi la réponse à ta demande et renvoie l'agent compléter ce qui manque : un court appel de plus."
          checked={agent.check_claims ?? true}
          onChange={(check_claims) => set({ check_claims })}
        />
        <ModelOption
          label="Faire relire le travail par un autre model"
          description="Quand l'agent a modifié des fichiers, ce model lit les changements, une fois par demande, et l'agent corrige ce qui est juste. Plus sûr, mais un peu plus long, et la relecture est facturée en plus."
          value={agent.reviewer}
          onChange={(reviewer) => set({ reviewer })}
          draft={draft}
          apiModels={apiModels}
          models={[]}
        />
      </Section>

      {expert && (
        <Section
          title="Génération"
          description="Envoyés avec chaque requête, quel que soit le model choisi."
        >
          <Field
            group
            label="Longueur d'une réponse"
            hint={
              agent.max_tokens === 0
                ? "Model local : un quart du context, pour écrire des fichiers entiers. API : 12,8 % du context, au moins 4 096 tokens. Thinking compris."
                : undefined
            }
          >
            <Segmented
              label="Longueur d'une réponse"
              value={agent.max_tokens === 0 ? "auto" : "fixed"}
              options={[
                { id: "auto", label: "Automatique" },
                { id: "fixed", label: "Fixe" },
              ]}
              onChange={(mode) => {
                if (mode === "auto") set({ max_tokens: 0 });
                else if (agent.max_tokens === 0) set({ max_tokens: 16_384 });
              }}
            />
            {agent.max_tokens > 0 && (
              <input
                type="number"
                aria-label="Longueur d'une réponse en tokens"
                value={agent.max_tokens}
                min={64}
                max={128_000}
                step={256}
                onChange={(event) => set({ max_tokens: Number(event.target.value) })}
              />
            )}
          </Field>
          <NumberField
            label="Temperature"
            hint="Basse : tool calls plus fiables. Haute : texte plus varié."
            value={agent.temperature}
            min={0}
            max={2}
            step={0.05}
            onChange={(temperature) => set({ temperature })}
          />
          <NumberField
            label="Top-p"
            value={agent.top_p}
            min={0.01}
            max={1}
            step={0.01}
            onChange={(top_p) => set({ top_p })}
          />
          <Toggle
            checked={agent.preserve_reasoning}
            onChange={(preserve_reasoning) => set({ preserve_reasoning })}
            label="Renvoyer le thinking au model"
            description="Le model relit son thinking précédent. Meilleure continuité, context rempli plus vite. Un model local a son propre réglage, dans Models, et un model DeepSeek le relit d'office."
          />
          <Toggle
            checked={agent.structured_tools}
            onChange={(structured_tools) => set({ structured_tools })}
            label="Tool calls contraints par grammaire"
            description="Model local seulement. Force des appels en JSON valide quand le model gère mal le format d'appel natif."
          />
        </Section>
      )}
    </>
  );
}
