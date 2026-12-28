import type { AgentFound } from "../../lib/types";
import { accountName } from "../settings/LocalAgents";
import type { PaletteAction } from "./CommandPalette";

/** The conversations of the other agents by folder, the one on screen first. */
export function agentActions(
  found: AgentFound[],
  current: string,
  open: (session: AgentFound) => void,
): PaletteAction[] {
  const folders = [...new Set(found.map((session) => session.folder))];
  folders.sort((a, b) => Number(b === current) - Number(a === current));
  return folders.flatMap((folder) =>
    found
      .filter((session) => session.folder === folder)
      .map((session) => ({
        id: `${session.program} ${session.config_dir} ${session.id}`,
        group: folder,
        label: session.title,
        hint: `${accountName(session.program, session.config_dir)}, ${new Date(session.updated_at).toLocaleDateString("fr-FR", { day: "numeric", month: "short" })}`,
        run: () => open(session),
      })),
  );
}
