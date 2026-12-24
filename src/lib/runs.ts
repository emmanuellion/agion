import type { Config, Message, Session, SessionModel, SessionSummary } from "./types";
import { activeProfile } from "./format";
import { isClaudeCode, isLocalUrl, LOCAL } from "./models";

/** Conversations an API answers at once; the backend holds the same limit. */
export const MAX_API_RUNS = 4;

/** Claude keeps what it read for an hour, then reads it all again at full price. */
const COLD_AFTER = 60 * 60_000;
/** Under this, a summary would spare little. */
const HEAVY = 60_000;

/** Tokens the next message makes Claude read again at full price, 0 when it is few. */
export function coldTokens(session: Session | null, now: number): number {
  const tokens = session?.claude?.tokens ?? 0;
  return session && tokens >= HEAVY && now - session.updated_at > COLD_AFTER ? tokens : 0;
}

/**
 * How long the service of this model keeps what it read, in milliseconds; null on
 * this computer. Same figures as `cache_life` in config.rs, plus Claude Code, which
 * asks for an hour itself.
 */
export function cacheLife(own: Config): number | null {
  if (own.model.provider !== "api") return null;
  if (isClaudeCode(own, own.model.active_profile)) return COLD_AFTER;
  const profile = activeProfile(own);
  if (!profile || isLocalUrl(profile.base_url)) return null;
  const model = profile.model.toLowerCase();
  if (profile.messages_api || model.includes("claude")) return 5 * 60_000;
  return model.includes("deepseek") ? 24 * COLD_AFTER : COLD_AFTER;
}

/** When the service last read the conversation; 0 before its first answer. */
export const lastRead = (messages: Message[]): number =>
  messages.reduce(
    (at, { role, created_at }) => (role === "user" ? at : Math.max(at, created_at)),
    0,
  );

/**
 * The conversation to wait for before the one on screen, on the model `own`,
 * can start: another one generating on the same kind of model, a service or
 * this computer, once every place there is taken. Null while there is room.
 */
export function blockingRun(
  runs: Record<string, { state: string }>,
  sessions: SessionSummary[],
  currentId: string | null,
  config: Config,
  own?: SessionModel | null,
): { id: string; title: string } | null {
  const isLocal = (choice?: SessionModel | null) =>
    choice ? choice.profile === LOCAL : config.model.provider === "local";
  const local = isLocal(own);
  const capacity = local ? Math.max(1, config.server.parallel) : MAX_API_RUNS;
  const same = (id: string) => isLocal(sessions.find((item) => item.id === id)?.choice) === local;
  const running = Object.keys(runs).filter((id) => runs[id].state === "running" && same(id));
  const others = running.filter((id) => id !== currentId);
  if (others.length === 0 || running.length < capacity) return null;
  const id = others[0];
  return { id, title: sessions.find((item) => item.id === id)?.title ?? "une autre conversation" };
}
