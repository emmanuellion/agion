import type { ClaudeFound } from "../../lib/types";
import { accountName } from "../settings/ClaudeCode";
import type { PaletteAction } from "./CommandPalette";

/** The conversations of Claude Code by folder, the one on screen first. */
export function claudeActions(
  found: ClaudeFound[],
  current: string,
  open: (session: ClaudeFound) => void,
): PaletteAction[] {
  const folders = [...new Set(found.map((session) => session.folder))];
  folders.sort((a, b) => Number(b === current) - Number(a === current));
  return folders.flatMap((folder) =>
    found
      .filter((session) => session.folder === folder)
      .map((session) => ({
        id: `${session.config_dir} ${session.id}`,
        group: folder,
        label: session.title,
        hint: `${accountName(session.config_dir)}, ${new Date(session.updated_at).toLocaleDateString("fr-FR", { day: "numeric", month: "short" })}`,
        run: () => open(session),
      })),
  );
}
