import { Section, patchAgent, type TabProps } from "./fields";

export function InstructionsTab({ draft, update }: TabProps) {
  return (
    <Section
      title="Custom instructions"
      description="Ajoutées à chaque conversation : qui tu es, ce que tu fais, comment tu veux qu'on te réponde. Un projet peut en ajouter d'autres."
    >
      <div className="field">
        <textarea
          rows={6}
          value={draft.agent.custom_instructions}
          maxLength={8000}
          aria-label="Custom instructions"
          placeholder="Je suis comptable dans une PME. Réponds en français, court, avec des tableaux quand il y a des chiffres."
          onChange={(event) => patchAgent(update, { custom_instructions: event.target.value })}
        />
        <span className="hint">
          Un fichier AGION.md ou AGENTS.md dans le workspace s'y ajoute, pour ce dossier seulement.
        </span>
      </div>
    </Section>
  );
}
