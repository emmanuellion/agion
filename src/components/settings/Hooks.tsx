import { useState } from "react";
import { Plus, Trash2 } from "lucide-react";
import type { Hook } from "../../lib/types";
import { Field, Section, Segmented, patchAgent, type TabProps } from "./fields";

const WHEN: Array<{ id: Hook["when"]; label: string }> = [
  { id: "edit", label: "Après chaque modification" },
  { id: "end", label: "À la fin du travail" },
  { id: "before", label: "Avant une action" },
];

const EXAMPLE: Record<Hook["when"], string> = {
  edit: "npx prettier --write {file}",
  end: "npm test",
  before: "node verifier.js {tool} {args}",
};

/** The user's own commands, run around what the agent does. */
export function Hooks({ draft, update }: Pick<TabProps, "draft" | "update">) {
  const hooks = draft.agent.hooks;
  // Rows have no id: a removal draws them again, or a filter would stay under another hook.
  const [removals, setRemovals] = useState(0);
  const set = (next: Hook[]) => patchAgent(update, { hooks: next });
  const change = (index: number, patch: Partial<Hook>) =>
    set(hooks.map((hook, at) => (at === index ? { ...hook, ...patch } : hook)));

  return (
    <Section
      title="Hooks"
      description="Des commandes qu'Agion lance tout seul. Après une modification ou à la fin (formatage, tests), un échec est lu et corrigé par l'agent. Avant une action, un échec la bloque. Elles tournent sans demander ton accord, même si les commandes shell de l'agent sont désactivées. Un fichier changé par une commande shell ne déclenche pas celles d'après."
    >
      {hooks.map((hook, index) => (
        <div
          className="editor"
          key={`${removals} ${index}`}
          role="group"
          aria-label={`Hook ${index + 1}`}
        >
          <Segmented
            label="Quand la lancer"
            value={hook.when}
            options={WHEN}
            onChange={(when) => change(index, { when })}
          />
          <div className="grid">
            <Field
              label="Commande"
              hint={
                hook.when === "before"
                  ? "{tool} est le nom du tool, {file} le fichier visé, {args} un fichier JSON avec tous les arguments. Un code de sortie autre que 0 bloque l'action."
                  : "Lancée dans le workspace. {file} est remplacé par le fichier modifié."
              }
            >
              <input
                value={hook.command}
                placeholder={EXAMPLE[hook.when]}
                spellCheck={false}
                onChange={(event) => change(index, { command: event.target.value })}
              />
            </Field>
            <Field
              label="Fichiers concernés"
              hint={`Séparés par des virgules. Vide : ${hook.when === "before" ? "toutes les actions, commandes comprises" : "tous"}.`}
            >
              <input
                // Free while typing: a trailing comma must not vanish.
                defaultValue={hook.files.join(", ")}
                placeholder="*.ts, *.tsx, src/**/*.css"
                spellCheck={false}
                onChange={(event) =>
                  change(index, {
                    files: event.target.value
                      .split(",")
                      .map((filter) => filter.trim())
                      .filter(Boolean),
                  })
                }
              />
            </Field>
          </div>
          <div className="row">
            <button
              type="button"
              className="button button--quiet-danger"
              onClick={() => {
                setRemovals(removals + 1);
                set(hooks.filter((_, at) => at !== index));
              }}
            >
              <Trash2 size={15} aria-hidden />
              Supprimer
            </button>
          </div>
        </div>
      ))}
      <button
        type="button"
        className="button"
        onClick={() => set([...hooks, { command: "", files: [], when: "edit" }])}
      >
        <Plus size={15} aria-hidden />
        Ajouter un hook
      </button>
    </Section>
  );
}
