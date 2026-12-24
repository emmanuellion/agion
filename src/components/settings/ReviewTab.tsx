import type { ApiProbe } from "../../lib/types";
import { Section, patchAgent, type TabProps } from "./fields";
import { ModelOption } from "./ModelOption";

/** A second model reads the changes before the agent hands its work back. */
export function ReviewTab({
  draft,
  update,
  apiModels,
}: TabProps & { apiModels: Record<string, ApiProbe> }) {
  return (
    <Section title="Relecture" description="Un second avis avant que l'agent te rende son travail.">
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
