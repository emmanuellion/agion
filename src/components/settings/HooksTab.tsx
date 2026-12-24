import { Hooks } from "./Hooks";
import type { TabProps } from "./fields";

/** The user's own commands, run when the agent changes files. */
export function HooksTab({ draft, update }: TabProps) {
  return <Hooks draft={draft} update={update} />;
}
