import { useState } from "react";
import { Trash2 } from "lucide-react";
import type { Config } from "../../lib/types";
import { plain } from "../../lib/format";
import { Fold, Section, patchAgent, type TabProps } from "./fields";

type Rule = Config["agent"]["always_allow"][number];

/** What was accepted once and for all, by folder: there can be hundreds. */
export function RulesTab({ draft, update }: TabProps) {
  const [query, setQuery] = useState("");
  const rules = draft.agent.always_allow;
  const remove = (gone: Rule[]) =>
    patchAgent(update, { always_allow: rules.filter((rule) => !gone.includes(rule)) });

  const folders = new Map<string, Rule[]>();
  for (const rule of rules) {
    const folder = rule.folder ?? "";
    if (!plain(`${rule.label} ${folder}`).includes(plain(query.trim()))) continue;
    folders.set(folder, [...(folders.get(folder) ?? []), rule]);
  }

  return (
    <Section
      title="Toujours autorisé"
      description="Ne sert qu'avec « Valider les modifications ». Une suppression demande toujours ton accord."
    >
      {rules.length === 0 && (
        <p className="hint">
          Rien pour l'instant. Quand l'agent demande ton accord, « Toujours autoriser » ajoute
          l'action ici.
        </p>
      )}
      {rules.length > 8 && (
        <input
          type="search"
          value={query}
          placeholder="Rechercher une action ou un dossier"
          aria-label="Rechercher une action ou un dossier"
          onChange={(event) => setQuery(event.target.value)}
        />
      )}
      {rules.length > 0 && folders.size === 0 && <p className="hint">Aucun résultat.</p>}
      {folders.size > 0 && (
        <div className="folds">
          {[...folders].map(([folder, members]) => (
            <Fold
              key={folder}
              title={folder || "Partout"}
              count={`${members.length}`}
              open={folders.size === 1 || query.trim() !== ""}
              search={query.trim()}
            >
              {members.length > 1 && (
                <div className="allow-all">
                  <span className="allow-all__count" />
                  <button
                    type="button"
                    className="button button--small"
                    onClick={() => remove(members)}
                  >
                    {query.trim() ? "Retirer les résultats" : "Tout retirer"}
                  </button>
                </div>
              )}
              <ul className="folds__list">
                {members.map((rule, index) => (
                  <li key={index} className="allow-rule">
                    <span>{rule.label}</span>
                    <button
                      type="button"
                      className="icon-button"
                      title="Redemander à chaque fois"
                      aria-label={`Ne plus toujours autoriser ${rule.label}`}
                      onClick={() => remove([rule])}
                    >
                      <Trash2 size={15} aria-hidden />
                    </button>
                  </li>
                ))}
              </ul>
            </Fold>
          ))}
        </div>
      )}
    </Section>
  );
}
