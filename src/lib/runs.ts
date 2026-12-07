import type { Config, SessionSummary } from "./types";

/** Conversations an API answers at once; the backend holds the same limit. */
export const MAX_API_RUNS = 4;

/** How many conversations may generate at once with the settings' model. */
export function runCapacity(config: Config): number {
  return config.model.provider === "api" ? MAX_API_RUNS : Math.max(1, config.server.parallel);
}

/**
 * The conversation to wait for before the one on screen can start: another
 * one generating, once every place is taken. Null while there is room.
 */
export function blockingRun(
  runs: Record<string, { state: string }>,
  sessions: SessionSummary[],
  currentId: string | null,
  capacity: number,
): { id: string; title: string } | null {
  const running = Object.keys(runs).filter((id) => runs[id].state === "running");
  const others = running.filter((id) => id !== currentId);
  if (others.length === 0 || running.length < capacity) return null;
  const id = others[0];
  return { id, title: sessions.find((item) => item.id === id)?.title ?? "une autre conversation" };
}
