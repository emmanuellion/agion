import type { ReasoningEffort } from "../../lib/types";
import { NumberField, Section, Segmented, Toggle, patchAgent, type TabProps } from "./fields";

const EFFORTS: Array<{ id: ReasoningEffort; label: string }> = [
  { id: "none", label: "Aucune" },
  { id: "low", label: "Légère" },
  { id: "medium", label: "Moyenne" },
  { id: "high", label: "Poussée" },
];

export function AgentTab({ draft, update, expert }: TabProps) {
  const agent = draft.agent;
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);

  return (
    <>
      <Section
        title="Consignes personnelles"
        description="Ajoutées à chaque conversation : qui tu es, ce que tu fais, comment tu veux qu'on te réponde. Un projet peut en ajouter d'autres."
      >
        <div className="field">
          <textarea
            rows={6}
            value={agent.custom_instructions}
            maxLength={8000}
            aria-label="Consignes personnelles"
            placeholder="Je suis comptable dans une PME. Réponds en français, court, avec des tableaux quand il y a des chiffres."
            onChange={(event) => set({ custom_instructions: event.target.value })}
          />
          <span className="hint">
            Un fichier AGION.md ou AGENTS.md dans l'espace de travail s'y ajoute, pour ce dossier
            seulement.
          </span>
        </div>
      </Section>

      <Section
        title="Réflexion"
        description="Une réflexion plus poussée améliore les tâches complexes et ralentit les réponses. Elle se change aussi sous la zone de saisie."
      >
        <Segmented
          label="Réflexion avant de répondre"
          value={agent.reasoning_effort}
          options={EFFORTS}
          onChange={(reasoning_effort) => set({ reasoning_effort })}
        />
      </Section>

      <Section title="Limites" description="Ce qui borne le travail de l'agent sur un message.">
        <div className="grid">
          <NumberField
            label="Étapes par message"
            hint="Allers-retours entre le modèle et ses outils. Un site ou une refonte en demande des dizaines. Un modèle peut avoir les siennes, dans l'onglet Modèles."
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
                  Modèle local : un quart du contexte, pour écrire des fichiers entiers. API : 12,8
                  % du contexte, au moins 4 096 tokens. Réflexion comprise.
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
          {expert && (
            <NumberField
              label="Taille d'un résultat d'outil"
              hint="En caractères. Au-delà, le résultat est raccourci avant d'être rendu au modèle."
              value={agent.max_tool_output_chars}
              min={1000}
              max={200_000}
              step={1000}
              onChange={(max_tool_output_chars) => set({ max_tool_output_chars })}
            />
          )}
        </div>
      </Section>

      {expert && (
        <Section
          title="Génération"
          description="Envoyés avec chaque requête, quel que soit le modèle choisi."
        >
          <div className="grid">
            <NumberField
              label="Température"
              hint="Basse : appels d'outils plus fiables. Haute : texte plus varié."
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
            label="Renvoyer la réflexion au modèle"
            description="Le modèle relit ses réflexions précédentes. Meilleure continuité, contexte rempli plus vite. Un modèle local a son propre réglage, dans l'onglet Modèles."
          />
          <Toggle
            checked={agent.structured_tools}
            onChange={(structured_tools) => set({ structured_tools })}
            label="Appels d'outils contraints par grammaire"
            description="Modèle local seulement. Force des appels en JSON valide quand le modèle gère mal le format d'appel natif."
          />
        </Section>
      )}
    </>
  );
}
