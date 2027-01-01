import type { ApiProbe, ModelCandidate } from "../../lib/types";
import { NumberField, Section, Toggle, patchAgent, type TabProps } from "./fields";
import { ModelOption } from "./ModelOption";
import { SpendLimits } from "./SpendLimits";

/** How far the agent goes, what it may spend, and what takes over after that. */
export function LimitsTab({
  draft,
  update,
  expert,
  apiModels,
  models,
}: TabProps & { apiModels: Record<string, ApiProbe>; models: ModelCandidate[] }) {
  const agent = draft.agent;
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);

  return (
    <>
      <Section title="Travail sur un message">
        <NumberField
          label="Étapes par message"
          hint="Allers-retours entre le model et ses tools. Un site ou une refonte en demande des dizaines. Un model peut avoir les siennes, dans Models."
          value={agent.max_steps}
          min={1}
          max={500}
          onChange={(max_steps) => set({ max_steps })}
        />
      </Section>

      <Section
        title="Conversations longues"
        description="Chaque étape relit toute la conversation : plus elle est courte, moins ton abonnement ou ton crédit s'use."
      >
        <NumberField
          label="Auto-compact"
          hint="En tokens. Au-delà, le début de la conversation est résumé. 0 : jusqu'au maximum du model."
          value={agent.context_limit}
          min={0}
          max={2_000_000}
          step={50_000}
          onChange={(context_limit) => set({ context_limit })}
        />
        {expert && (
          <NumberField
            label="Taille d'un tool result"
            hint="En caractères. Au-delà, le résultat est raccourci avant d'être rendu au model."
            value={agent.max_tool_output_chars}
            min={1000}
            max={200_000}
            step={1000}
            onChange={(max_tool_output_chars) => set({ max_tool_output_chars })}
          />
        )}
        <Toggle
          checked={agent.compact_without_model}
          onChange={(compact_without_model) => set({ compact_without_model })}
          label="Compacter sans résumé"
          description="Le début est remplacé par un relevé : tes demandes, les fichiers touchés, le plan et les derniers échanges. Immédiat et sans token, mais moins fidèle qu'un résumé. Pour Claude Code, Codex et les autres agents de l'ordinateur, ne vaut que si tu compactes toi-même."
        />
      </Section>

      <SpendLimits
        limits={draft.limits}
        onChange={(limits) => update((config) => ({ ...config, limits }))}
      />

      <Section
        title="Quand ton usage est épuisé"
        description="Normalement, Agion attend que ton abonnement, ton quota ou ton crédit revienne."
      >
        <ModelOption
          label="Passer à un model de secours"
          description="Au lieu d'attendre, un autre model reprend la conversation là où elle s'est arrêtée. Il est facturé sur son propre compte. Les tâches planifiées ne s'en servent pas."
          value={agent.fallback}
          onChange={(fallback) => set({ fallback })}
          draft={draft}
          apiModels={apiModels}
          models={models}
        />
      </Section>
    </>
  );
}
