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
      "L'agent lit et cherche librement, et lance les tests du projet quand le sandbox les retient. Il attend ton accord pour le reste : écrire, supprimer, lancer une autre commande, ouvrir un fichier qui contient des clés.",
  },
  {
    id: "always_ask",
    title: "Tout valider",
    description: "Chaque tool call attend ton accord, même une simple lecture.",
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

  const pickWorkspace = async () => {
    try {
      const picked = await api.pickFolder();
      if (picked) patchAgent(update, { workspace: picked });
    } catch {
      // The field stays as it was: the path can still be typed by hand.
    }
  };

  return (
    <>
      <Section
        title="Workspace"
        description="Dossier par défaut des nouvelles conversations. Chacune peut choisir le sien dans la barre du haut."
      >
        <div className="field-row">
          <input
            value={draft.agent.workspace}
            aria-label="Workspace"
            spellCheck={false}
            onChange={(event) => patchAgent(update, { workspace: event.target.value })}
          />
          <button type="button" className="button" onClick={() => void pickWorkspace()}>
            Choisir
          </button>
        </div>
      </Section>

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
          description="Ce que tu as accepté une fois pour toutes. Ne sert qu'avec « Valider les modifications ». Une suppression demande toujours ton accord."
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

      <Section title="Isolation" description="Jusqu'où l'agent peut aller en dehors du workspace.">
        <Toggle
          checked={agent.sandbox_enabled}
          onChange={(sandbox_enabled) => set({ sandbox_enabled })}
          label="Sandbox pour Python et le shell"
          description="Écriture limitée au workspace et réseau coupé, sur macOS et Windows. Les tests et le build du projet partent alors sans validation. Ne s'applique pas à Claude Code, Codex et aux autres agents."
        />
        <Toggle
          checked={agent.sandbox_agents ?? false}
          onChange={(sandbox_agents) => set({ sandbox_agents })}
          label="Sandbox de Claude Code et de Codex"
          description="Sur macOS, leurs commandes n'écrivent que dans le dossier de travail et les dossiers temporaires, grâce à leur propre sandbox. En sortir demande ton accord ; avec « Sans validation », c'est refusé. Un site lancé dans Agion reste en dehors, et OpenCode, Gemini, Cursor et Command Code n'en ont pas."
        />
        <Toggle
          checked={agent.restrict_to_workspace}
          onChange={(restrict_to_workspace) => set({ restrict_to_workspace })}
          label="Mode restreint"
          description="Les tools de fichiers restent dans le workspace. Désactivé, l'agent lit et modifie des fichiers partout sur l'ordinateur. Python et les commandes ne sont limités que par le sandbox."
        />
        {agent.restrict_to_workspace && (
          <LinesField
            label="Autres dossiers accessibles"
            hint="Un chemin absolu par ligne. Les validations s'y appliquent comme ailleurs."
            value={agent.extra_allowed_paths}
            placeholder="/Users/moi/Projets"
            onChange={(extra_allowed_paths) => set({ extra_allowed_paths })}
          />
        )}
      </Section>

      {expert && (
        <Section
          title="Journal d'audit"
          description="Chaque tool exécuté et chaque validation y sont consignés, les plus récents en bas."
        >
          <pre className="audit">{audit || "Aucune action enregistrée."}</pre>
        </Section>
      )}
    </>
  );
}
