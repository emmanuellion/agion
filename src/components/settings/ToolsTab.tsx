import { Section, Toggle, patchAgent, type TabProps } from "./fields";
import { modelReadsImages } from "./ToolList";

export function ToolsTab({ draft, update }: TabProps) {
  const agent = draft.agent;

  return (
    <>
      <Section
        title="Capacités"
        description="Ce que l'agent peut utiliser en plus de lire et d'écrire des fichiers. Le web et les subagents se règlent à part."
      >
        <Toggle
          checked={agent.python_enabled}
          onChange={(python_enabled) => patchAgent(update, { python_enabled })}
          label="Python"
          description="Exécution de scripts, lecture et création de fichiers Word, Excel, PowerPoint et PDF."
        />
        <Toggle
          checked={agent.shell_enabled}
          onChange={(shell_enabled) => patchAgent(update, { shell_enabled })}
          label="Commandes shell"
          description="Commandes libres, tests et compilation du projet. Les lectures et les tests du projet partent seuls, le reste demande ton accord selon le mode de validation choisi."
        />
        <Toggle
          checked={agent.computer_enabled}
          onChange={(computer_enabled) => patchAgent(update, { computer_enabled })}
          label="Souris et clavier"
          description={`L'agent voit ton écran, clique et tape dans tes logiciels, sous Windows seulement. Chaque action demande ton accord, sauf sans validation. ${modelReadsImages(draft) ? "Les captures partent au provider du model." : "Le model choisi ne lit pas les images : il ne pourra pas s'en servir."}`}
        />
      </Section>
    </>
  );
}
