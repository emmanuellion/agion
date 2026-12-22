import { useEffect, useState } from "react";
import type { Config, ToolGroup, ToolInfo } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { riskLabel } from "../../lib/format";
import { Section, Toggle, patchAgent, patchTools, type TabProps } from "./fields";
import { McpServers } from "./McpServers";

const GROUPS: Array<[ToolGroup, string]> = [
  ["files", "Fichiers"],
  ["search", "Recherche dans les fichiers"],
  ["web", "Web"],
  ["code", "Code et commandes"],
  ["documents", "Documents"],
  ["memory", "Mémoire"],
  ["agent", "Organisation du travail"],
];

/** Whether the capability a tool needs is on in the settings being edited. */
function provided(tool: ToolInfo, draft: Config): boolean {
  switch (tool.requires) {
    case "web_search":
      return draft.tools.search_enabled;
    case "web_fetch":
      return draft.tools.fetch_enabled;
    case "python":
      return draft.agent.python_enabled;
    case "shell":
      return draft.agent.shell_enabled;
    case "subagents":
      return draft.agent.subagents_enabled;
    case "vision":
      return modelReadsImages(draft);
    case "skills":
      return (
        draft.agent.enabled_skills.length > 0 || draft.plugins.some((plugin) => plugin.enabled)
      );
    default:
      return true;
  }
}

/** Same rule as Config::vision on the Rust side. */
function modelReadsImages(draft: Config): boolean {
  if (draft.model.provider === "api") {
    return draft.model.profiles.some(
      (profile) => profile.id === draft.model.active_profile && profile.vision,
    );
  }
  return (
    draft.server.mmproj.trim() !== "" ||
    draft.server.extra_args.some((arg) =>
      ["--mmproj", "-mm", "--mmproj-url", "-mmu"].includes(arg.trim()),
    )
  );
}

export function ToolsTab(props: TabProps) {
  const { draft, update, expert } = props;
  const [tools, setTools] = useState<ToolInfo[]>([]);
  const [error, setError] = useState<string | null>(null);
  const agent = draft.agent;
  const disabled = draft.tools.disabled;

  useEffect(() => {
    api
      .listTools()
      .then(setTools)
      .catch((cause) => setError(errorMessage(cause)));
  }, []);

  const toggle = (name: string, enabled: boolean) =>
    patchTools(update, {
      disabled: enabled ? disabled.filter((item) => item !== name) : [...disabled, name],
    });
  const offered = tools.filter(
    (tool) => provided(tool, draft) && !disabled.includes(tool.name),
  ).length;

  return (
    <>
      <Section
        title="Capacités"
        description="Ces interrupteurs ouvrent ou ferment des familles entières d'outils. L'accès au web se règle dans Web."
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
          description="Commandes libres, tests et compilation du projet. Chaque commande demande ton accord, sauf sans validation."
        />
        <Toggle
          checked={agent.subagents_enabled}
          onChange={(subagents_enabled) => patchAgent(update, { subagents_enabled })}
          label="Sous-agents"
          description={`L'agent peut confier une mission à un second agent, dont il choisit le modèle parmi tes connexions et l'effort. Ses modifications demandent les mêmes validations.${expert ? " Proposé à partir de 32 000 tokens de contexte." : ""}`}
        />
      </Section>

      <McpServers {...props} />

      {expert && (
        <Section
          title="Outils proposés au modèle"
          description={`${offered} outils sur ${tools.length}. Moins il y en a, plus un petit modèle choisit juste, et plus il reste de contexte. Seuls les plus courants sont décrits en entier à chaque message ; le modèle demande le mode d'emploi des autres.`}
        >
          {error && <p className="form-error">{error}</p>}
          {GROUPS.map(([group, title]) => {
            const members = tools.filter((tool) => tool.group === group);
            if (members.length === 0) return null;
            return (
              <div className="tool-group" key={group}>
                <h4>{title}</h4>
                {members.map((tool) => (
                  <Toggle
                    key={tool.name}
                    checked={provided(tool, draft) && !disabled.includes(tool.name)}
                    disabled={!provided(tool, draft)}
                    onChange={(enabled) => toggle(tool.name, enabled)}
                    label={
                      <>
                        {tool.name}
                        <span className={`tool-risk risk-${tool.risk}`}>
                          {riskLabel(tool.risk)}
                        </span>
                      </>
                    }
                    description={
                      provided(tool, draft)
                        ? tool.description
                        : tool.requires === "vision"
                          ? "Indisponible : le modèle choisi ne lit pas les images (Réglages > Modèles)."
                          : tool.requires === "skills"
                            ? "Indisponible : aucune compétence n'est activée (Réglages > Compétences)."
                            : tool.requires === "web_search" || tool.requires === "web_fetch"
                              ? "Indisponible : l'accès au web est désactivé (Réglages > Web)."
                              : "Indisponible : la capacité correspondante est désactivée plus haut."
                    }
                  />
                ))}
              </div>
            );
          })}
        </Section>
      )}
    </>
  );
}
