import { AtSign, SquareSlash } from "lucide-react";
import { Fragment } from "react";
import type { McpPrompt, McpResource, Skill } from "../../lib/types";
import type { Reference } from "../../lib/quotes";
import { cn } from "../../lib/format";

/** One entry of the `/` menu (a command, a skill, what an MCP server offers), or what `@` refers to. */
export interface SlashItem {
  id: string;
  /** What is shown: "/blender", "/plan", or the title of an MCP prompt. */
  label: string;
  description: string;
  /** Where it comes from: "Agent" or "MCP <server>". */
  source: string;
  kind: "command" | "skill" | "prompt" | "resource" | "file" | "session";
  skill?: Skill;
  prompt?: McpPrompt;
  resource?: McpResource;
  session?: Reference;
  /** Heading it is listed under; items of a group are given next to each other. */
  group?: string;
}

interface Props {
  /** Files and conversations, after `@`. */
  at?: boolean;
  /** What is typed after the slash. */
  query: string;
  /** Commands, skills and MCP prompts that match what is typed. */
  items: SlashItem[];
  /** Index of the highlighted item. */
  active: number;
  onActive: (index: number) => void;
  onPick: (item: SlashItem) => void;
}

/** Commands, skills and MCP prompts offered when a message starts with `/`. */
export function SlashMenu({ at = false, query, items, active, onActive, onPick }: Props) {
  const title = at ? "Fichiers et conversations" : "Skills et commandes";
  const Icon = at ? AtSign : SquareSlash;
  return (
    <div className="slash" role="listbox" aria-label={title}>
      <div className="slash__heading">
        <Icon size={12} aria-hidden />
        {title}
        <span className="slash__hint">Entrée pour choisir</span>
      </div>
      {items.length === 0 ? (
        <div className="menu__empty">Rien ne correspond à « {query} ».</div>
      ) : (
        <div className="menu__items">
          {items.map((item, index) => (
            <Fragment key={item.id}>
              {item.group && item.group !== items[index - 1]?.group && (
                <div className="slash__group" role="presentation">
                  {item.group}
                </div>
              )}
              <button
                type="button"
                role="option"
                aria-selected={index === active}
                className={cn("menu__item", index === active && "is-active")}
                // The arrows move past the visible rows: keep the active one in view.
                ref={
                  index === active ? (el) => el?.scrollIntoView?.({ block: "nearest" }) : undefined
                }
                // Not on enter: rows scrolled under a still mouse would take the choice back.
                onMouseMove={() => index !== active && onActive(index)}
                onMouseDown={(event) => {
                  // Keeps the focus in the box.
                  event.preventDefault();
                  onPick(item);
                }}
              >
                <div className="menu__text">
                  <span className="menu__label">
                    {item.label}
                    {item.source && <span className="menu__badge">{item.source}</span>}
                  </span>
                  {item.description && <span className="menu__desc">{item.description}</span>}
                </div>
              </button>
            </Fragment>
          ))}
        </div>
      )}
    </div>
  );
}
