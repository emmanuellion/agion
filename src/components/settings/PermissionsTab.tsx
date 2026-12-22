import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import type { ApprovalMode } from "../../lib/types";
import { api } from "../../lib/api";
import { cn } from "../../lib/format";
import { LinesField, Section, Toggle, patchAgent, type TabProps } from "./fields";

const APPROVALS: Array<{
  id: ApprovalMode;
  title: string;
  description: string;
}> = [
  {
    id: "auto_safe",
    title: "Valider les modifications",
    description:
      "L'agent lit et cherche librement. Il attend ton accord pour écrire, supprimer ou lancer une commande.",
  },
  {
    id: "always_ask",
    title: "Tout valider",
    description: "Chaque appel d'outil attend ton accord, même une simple lecture.",
  },
  {
    id: "auto_all",
    title: "Sans validation",
    description: "L'agent agit seul. À réserver à un dossier que tu peux perdre.",
  },
];

/** Everything that limits what the agent may do, and the record of what it did. */
export function PermissionsTab({ draft, update, expert }: TabProps) {
  const agent = draft.agent;
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);
  const [audit, setAudit] = useState("");
  useEffect(() => {
    api
      .getAuditTail(60)
      .then(setAudit)
      .catch(() => setAudit(""));
  }, []);

  return (
    <>
      <Section
        title="Validation des actions"
        description="Ce choix se change aussi sous la zone de saisie, pendant une conversation."
      >
        <div className="options" role="radiogroup" aria-label="Validation des actions">
          {APPROVALS.map((mode) => (
            <button
              type="button"
              key={mode.id}
              role="radio"
              aria-checked={agent.approval_mode === mode.id}
              className={cn("option", agent.approval_mode === mode.id && "is-selected")}
              onClick={() => set({ approval_mode: mode.id })}
            >
              <span className="option__radio" aria-hidden />
              <span>
                <span className="option__title">{mode.title}</span>
                <span className="hint">{mode.description}</span>
              </span>
            </button>
          ))}
        </div>
      </Section>

      {agent.always_allow.length > 0 && (
        <Section
          title="Toujours autorisé"
          description="Ce que tu as accepté une fois pour toutes. Ne sert qu'avec « Valider les modifications ». Une suppression ou un accès hors de l'espace de travail demande toujours ton accord."
        >
          <ul className="starter-list">
            {agent.always_allow.map((rule, index) => (
              <li key={index} className="allow-rule">
                <span>
                  {rule.label}
                  {rule.folder && <span className="hint">Dans {rule.folder}</span>}
                </span>
                <button
                  type="button"
                  className="icon-button"
                  title="Redemander à chaque fois"
                  aria-label={`Ne plus toujours autoriser ${rule.label}`}
                  onClick={() =>
                    set({ always_allow: agent.always_allow.filter((_, at) => at !== index) })
                  }
                >
                  <Trash2 size={15} aria-hidden />
                </button>
              </li>
            ))}
          </ul>
        </Section>
      )}

      <Section
        title="Isolation"
        description="L'agent travaille dans l'espace de travail, choisi dans Général."
      >
        <Toggle
          checked={agent.sandbox_enabled}
          onChange={(sandbox_enabled) => set({ sandbox_enabled })}
          label="Bac à sable pour Python et le shell"
          description="Écriture limitée à l'espace de travail et réseau coupé, sur macOS et Windows."
        />
        {expert && (
          <>
            <LinesField
              label="Autres dossiers accessibles"
              hint="Un chemin absolu par ligne. Les validations s'y appliquent comme ailleurs."
              value={agent.extra_allowed_paths}
              placeholder="/Users/moi/Projets"
              onChange={(extra_allowed_paths) => set({ extra_allowed_paths })}
            />
            <Toggle
              checked={agent.allow_outside_workspace}
              onChange={(allow_outside_workspace) => set({ allow_outside_workspace })}
              label="Autoriser tout l'ordinateur"
              description="L'agent peut viser n'importe quel chemin. Chaque accès hors de l'espace de travail demande quand même ton accord."
            />
          </>
        )}
      </Section>

      {expert && (
        <Section
          title="Journal d'audit"
          description="Chaque outil exécuté et chaque validation y sont consignés, les plus récents en bas."
        >
          <pre className="audit">{audit || "Aucune action enregistrée."}</pre>
        </Section>
      )}
    </>
  );
}
