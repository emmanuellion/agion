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
    saved.model_path !== before?.model_path || launch(saved) !== launch(before ?? undefined);
  return changed ? "restart" : "none";
}

/** The server options read when it starts; the others apply while it runs. */
function launch(config: Config | undefined): string {
  if (!config) return "";
  const {
    auto_start: _atOpening,
    idle_unload_minutes: _whenIdle,
    // Limits of the agent, read at each message.
    max_steps: _steps,
    max_tokens: _tokens,
    ...options
  } = config.server;
  return JSON.stringify(options);
}
