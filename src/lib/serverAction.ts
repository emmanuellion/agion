import type { Config } from "./types";

/** What the local server needs once the settings are saved. */
export type ServerAction = "none" | "restart" | "stop";

/**
 * A running server keeps the model and the options it started with: a change
 * of either asks for a restart. A model taken away leaves nothing to restart
 * with, so the server stops, even while it is still loading.
 */
export function serverActionAfterSave(
  before: Config | null,
  saved: Config,
  state: string | undefined,
): ServerAction {
  if (!saved.model_path) return state === "running" || state === "starting" ? "stop" : "none";
  if (state !== "running") return "none";
  const changed =
    saved.model_path !== before?.model_path ||
    JSON.stringify(saved.server) !== JSON.stringify(before?.server);
  return changed ? "restart" : "none";
}
