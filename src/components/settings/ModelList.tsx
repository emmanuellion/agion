import { useId, useState, type ReactNode } from "react";
import type { Config } from "../../lib/types";
import { formatNumber } from "../../lib/format";
import {
  choiceLabel,
  found,
  setSubagentsAllowed,
  subagentAllowed,
  type ModelChoice,
  type ModelGroup,
} from "../../lib/models";
import { Segmented, type TabProps } from "./fields";

type Draft = Pick<TabProps, "draft" | "update">;

const keyOf = (group: ModelGroup, item: ModelChoice) => `${group.id} ${item.model}`;

/** The models of these connections the sub-agents may use. */
export const allowedOf = (config: Config, group: ModelGroup): ModelChoice[] =>
  group.models.filter((item) => subagentAllowed(config, group, item.model));

/** A search, and the allowed models alone. `placeholder` also names the field. */
export function useModelFilter(config: Config, groups: ModelGroup[]) {
  const [query, setQuery] = useState("");
  // Those allowed when the filter was set: one just removed stays, to be put back.
  const [kept, setKept] = useState<Set<string> | null>(null);
  const shown = (group: ModelGroup) =>
    found(query, group).filter((item) => !kept || kept.has(keyOf(group, item)));
  const bar = (placeholder = "Rechercher un model") => (
    <div className="model-filter">
      <input
        type="search"
        value={query}
        placeholder={placeholder}
        aria-label={placeholder}
        spellCheck={false}
        onChange={(event) => setQuery(event.target.value)}
      />
      <Segmented
        label="Models affichés"
        value={kept ? "allowed" : "all"}
        options={[
          { id: "all", label: "Tous" },
          { id: "allowed", label: "Autorisés" },
        ]}
        onChange={(id) =>
          setKept(
            id === "all"
              ? null
              : new Set(
                  groups.flatMap((group) =>
                    allowedOf(config, group).map((item) => keyOf(group, item)),
                  ),
                ),
          )
        }
      />
    </div>
  );
  return {
    query,
    setQuery,
    shown,
    bar,
    /** What is on screen was chosen: changes with it, empty when nothing is. */
    search: `${query.trim()}${kept ? " +" : ""}`,
  };
}

/** Models of one connection, each with its switch for the sub-agents, and all of them at once. */
export function ModelList({
  draft,
  update,
  group,
  models,
  context,
  note,
  counted = true,
}: Draft & {
  group: ModelGroup;
  /** Those on screen. */
  models: ModelChoice[];
  /** In place of the size of the context. */
  context?: (item: ModelChoice) => ReactNode;
  /** Said under the name. */
  note?: (item: ModelChoice) => ReactNode;
  /** False when the title above already gives the count. */
  counted?: boolean;
}) {
  const id = useId();
  const names = models.map((item) => item.model);
  const partial = models.length < group.models.length;
  const allowed = names.filter((model) => subagentAllowed(draft, group, model)).length;
  const set = (changed: string[], allow: boolean) =>
    // From the latest settings: two quick clicks both count.
    update((config) => ({
      ...config,
      agent: {
        ...config.agent,
        subagent_models: setSubagentsAllowed(config, group, changed, allow),
      },
    }));
  return (
    <>
      {models.length > 1 && (
        <div className="allow-all">
          <span className="allow-all__count">
            {counted &&
              (partial
                ? `${models.length} models affichés`
                : `${allowed} sur ${models.length} pour les subagents`)}
          </span>
          <button
            type="button"
            className="button button--small"
            disabled={allowed === models.length}
            onClick={() => set(names, true)}
          >
            {partial ? "Autoriser les résultats" : "Tout autoriser"}
          </button>
          <button
            type="button"
            className="button button--small"
            disabled={allowed === 0}
            onClick={() => set(names, false)}
          >
            {partial ? "Retirer les résultats" : "Tout retirer"}
          </button>
        </div>
      )}
      <ul className="model-list" aria-label={group.name}>
        {models.map((item, index) => {
          const label = choiceLabel(item);
          return (
            <li key={item.model} className="model-row">
              {/* Named by its id: the field of the context comes before the switch. */}
              <label className="toggle" htmlFor={`${id}-${index}`}>
                <span className="model-row__name">
                  {label}
                  {note?.(item)}
                </span>
                <span className="model-row__context">
                  {context
                    ? context(item)
                    : item.contextWindow && `${formatNumber(item.contextWindow)} tokens`}
                </span>
                <input
                  id={`${id}-${index}`}
                  type="checkbox"
                  role="switch"
                  aria-label={`${label} pour les subagents`}
                  checked={subagentAllowed(draft, group, item.model)}
                  onChange={(event) => set([item.model], event.target.checked)}
                />
                <span className="switch" aria-hidden />
              </label>
            </li>
          );
        })}
      </ul>
    </>
  );
}
