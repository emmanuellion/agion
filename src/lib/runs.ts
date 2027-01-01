import type { ApiProfile, Config, Message, Session, SessionModel, SessionSummary } from "./types";
import { activeProfile } from "./format";
import { agentOf, isLocalUrl, LOCAL } from "./models";

/** Conversations an API answers at once; the backend holds the same limit. */
const MAX_API_RUNS = 4;

/** Claude keeps what it read for an hour, then reads it all again at full price. */
const COLD_AFTER = 60 * 60_000;
/** Under this, a summary would spare little. */
const HEAVY = 60_000;

/** Tokens the next message makes Claude read again at full price, 0 when it is few. */
export function coldTokens(session: Session | null, now: number): number {
  const tokens = session?.claude?.tokens ?? 0;
  const read = Math.max(session?.updated_at ?? 0, session?.warmed_at ?? 0);
  return tokens >= HEAVY && now - read > COLD_AFTER ? tokens : 0;
}

/**
 * How long the service of this model keeps what it read, in milliseconds; null on
 * this computer. Same figures as `cache_life` in config.rs, plus Claude Code, which
 * asks for an hour itself.
 */
export function cacheLife(own: Config): number | null {
  if (own.model.provider !== "api") return null;
  if (agentOf(own, own.model.active_profile) === "claude-code") return COLD_AFTER;
  const profile = activeProfile(own);
  if (!profile || isLocalUrl(profile.base_url)) return null;
  if (marksCache(profile)) return 5 * 60_000;
  return profile.model.toLowerCase().includes("deepseek") ? 24 * COLD_AFTER : COLD_AFTER;
}

/**
 * How often Agion has the service read a paused conversation again, in minutes, so
 * that it stays in its cache. Null where it cannot: see `warm.rs`.
 */
export function warmEvery(own: Config): number | null {
  if (own.model.provider !== "api") return null;
  if (agentOf(own, own.model.active_profile) === "claude-code") return 55;
  const profile = activeProfile(own);
  return profile && !isLocalUrl(profile.base_url) && marksCache(profile) ? 4 : null;
}

/** Its cache only holds what the requests mark, for five minutes. As `marks_cache`
 * and `speaks_messages` in config.rs. */
function marksCache({ base_url, messages_api, model }: ApiProfile): boolean {
  const at = (host: string) => base_url.includes(host);
  const named = (name: string) => model.toLowerCase().includes(name);
  return (
    messages_api ||
    named("claude") ||
    at("//api.anthropic.com") ||
    at("aliyuncs.com") ||
    (at("openrouter.ai") && named("qwen")) ||
    (at("ai-gateway.vercel.sh") && (named("qwen") || named("minimax")))
  );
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
