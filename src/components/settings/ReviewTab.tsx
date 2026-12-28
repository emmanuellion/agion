import type { ApiProbe } from "../../lib/types";
import { Section, Toggle, patchAgent, type TabProps } from "./fields";
import { ModelOption } from "./ModelOption";

/** What is checked before the agent hands its work back. */
export function ReviewTab({
  draft,
  update,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  return (
    <Section
      title="Relecture"
      description="Ce qui est contrôlé avant que l'agent te rende son travail."
    >
      <Toggle
        label="Demander la preuve de ce que dit l'agent"
        description="Quand il écrit « les tests passent » et que la conversation ne le montre pas, Agion le lui renvoie une fois. Désactivé, la preuve ou son absence s'affiche quand même sous la réponse."
        checked={draft.agent.prove_answers ?? true}
        onChange={(prove_answers) => patchAgent(update, { prove_answers })}
      />
      <ModelOption
        label="Faire relire le travail par un autre model"
        description="Quand l'agent a modifié des fichiers, ce model lit les changements, une fois par demande, et l'agent corrige ce qui est juste. Plus sûr, mais un peu plus long, et la relecture est facturée en plus."
        value={draft.agent.reviewer}
        onChange={(reviewer) => patchAgent(update, { reviewer })}
        draft={draft}
        apiModels={apiModels}
        models={[]}
      />
    </Section>
  );
}
