import { EFFORTS, effortsOf, fitEffort } from "../../lib/efforts";
import type { ApiProbe, ModelCandidate } from "../../lib/types";
import { NumberField, Section, Segmented, Toggle, patchAgent, type TabProps } from "./fields";
import { ModelOption } from "./ModelOption";
import { SpendLimits } from "./SpendLimits";

export function AgentTab({
  draft,
  update,
  expert,
  apiModels,
  models,
}: TabProps & { apiModels: Record<string, ApiProbe>; models: ModelCandidate[] }) {
  const agent = draft.agent;
  const levels = effortsOf(draft, apiModels);
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);

  return (
    <>
      {levels.length > 0 && (
        <Section
          title="Effort"
          description="Un effort plus élevé améliore les tâches complexes et ralentit les réponses. Ce choix vaut pour les nouvelles conversations : chacune garde ensuite le sien, sous sa zone de saisie."
        >
          <Segmented
            label="Effort"
            value={fitEffort(agent.reasoning_effort, levels)}
            options={EFFORTS.filter((item) => levels.includes(item.id))}
            onChange={(reasoning_effort) => set({ reasoning_effort })}
          />
        </Section>
      )}

      <Section
        title="Limite d'usage"
        description="Quand ton abonnement, ton quota ou ton crédit est épuisé, Agion attend normalement qu'il revienne."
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

      <Section title="Limites" description="Ce qui borne le travail de l'agent sur un message.">
        <div className="grid">
          <NumberField
            label="Étapes par message"
            hint="Allers-retours entre le model et ses tools. Un site ou une refonte en demande des dizaines. Un model peut avoir les siennes, dans Models."
            value={agent.max_steps}
            min={1}
            max={500}
            onChange={(max_steps) => set({ max_steps })}
          />
          {expert && (
            <div className="field">
              <span className="field__label">Longueur d'une réponse</span>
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
              {agent.max_tokens === 0 ? (
                <span className="hint">
                  Model local : un quart du context, pour écrire des fichiers entiers. API : 12,8 %
                  du context, au moins 4 096 tokens. Thinking compris.
                </span>
              ) : (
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
            </div>
          )}
          <NumberField
            label="Auto-compact"
            hint="En tokens. Au-delà, le début de la conversation est résumé. Chaque étape relit toute la conversation : plus c'est petit, moins ton abonnement ou ton crédit s'use. 0 : jusqu'au maximum du model."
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
        </div>
        <Toggle
          checked={agent.compact_without_model}
          onChange={(compact_without_model) => set({ compact_without_model })}
          label="Compacter sans résumé"
          description="Agion remplace le début de la conversation par un relevé : tes demandes mot pour mot, les fichiers lus et modifiés, les derniers appels, le plan et les dernières réponses. Immédiat et sans token, surtout utile avec un model local, mais moins fidèle qu'un résumé écrit par le model. Claude Code, Codex et les autres agents de cet ordinateur gardent leur propre auto-compact : pour eux, ce réglage ne vaut que pour /compact et le bouton Compact."
        />
      </Section>

      <SpendLimits
        limits={draft.limits}
        onChange={(limits) => update((config) => ({ ...config, limits }))}
      />

      {expert && (
        <Section
          title="Génération"
          description="Envoyés avec chaque requête, quel que soit le model choisi."
        >
          <div className="grid">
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
          </div>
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
