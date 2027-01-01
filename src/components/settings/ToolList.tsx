import { useEffect, useState } from "react";
import type { Config, ToolGroup, ToolInfo } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { plain, riskLabel } from "../../lib/format";
import { toolDescription } from "../../lib/i18n";
import { Fold, Section, Toggle, patchTools, type TabProps } from "./fields";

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
    case "computer":
      return draft.agent.computer_enabled && modelReadsImages(draft);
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
export function modelReadsImages(draft: Config): boolean {
  if (draft.model.provider === "api") {
    return draft.model.profiles.some(
      (profile) => profile.id === draft.model.active_profile && !profile.text_only,
    );
  }
  return (
    draft.server.mmproj.trim() !== "" ||
    draft.server.extra_args.some((arg) =>
      ["--mmproj", "-mm", "--mmproj-url", "-mmu"].includes(arg.trim()),
    )
  );
}

/** Every tool, by kind, with a switch each. */
export function ToolList({ draft, update }: TabProps) {
  const [tools, setTools] = useState<ToolInfo[]>([]);
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string | null>(null);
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
  const offered = (list: ToolInfo[]) =>
    list.filter((tool) => provided(tool, draft) && !disabled.includes(tool.name)).length;
  const groups = GROUPS.map(([group, title]) => ({
    group,
    title,
    all: tools.filter((tool) => tool.group === group),
  }))
    .map((item) => ({
      ...item,
      members: item.all.filter((tool) =>
        plain(`${tool.name} ${toolDescription(tool)}`).includes(plain(query.trim())),
      ),
    }))
    .filter(({ members }) => members.length > 0);

  return (
    <Section
      title="Tools proposés au model"
      description={`${offered(tools)} tools sur ${tools.length}. Moins il y en a, plus un petit model choisit juste, et plus il reste de context. Seuls les plus courants sont décrits en entier à chaque message ; le model demande le mode d'emploi des autres.`}
    >
      {error && <p className="form-error">{error}</p>}
      {tools.length > 8 && (
        <input
          type="search"
          value={query}
          placeholder="Rechercher un tool"
          aria-label="Rechercher un tool"
          onChange={(event) => setQuery(event.target.value)}
        />
      )}
      {tools.length > 0 && groups.length === 0 && <p className="hint">Aucun résultat.</p>}
      {groups.length > 0 && (
        <div className="folds">
          {groups.map(({ group, title, all, members }) => (
            <Fold
              key={group}
              title={title}
              count={`${offered(all)} sur ${all.length}`}
              open={query.trim() !== ""}
              search={query.trim()}
            >
              <div className="folds__list" role="group" aria-label={title}>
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
                        ? toolDescription(tool)
                        : tool.requires === "vision"
                          ? "Indisponible : le model choisi ne lit pas les images (Réglages > Models)."
                          : tool.requires === "skills"
                            ? "Indisponible : aucun skill n'est activé (Réglages > Skills)."
                            : tool.requires === "web_search" || tool.requires === "web_fetch"
                              ? "Indisponible : l'accès au web est désactivé (Réglages > Web)."
                              : "Indisponible : la capacité correspondante est désactivée, dans Tools ou Subagents."
                    }
                  />
                ))}
              </div>
            </Fold>
          ))}
        </div>
      )}
    </Section>
  );
}
