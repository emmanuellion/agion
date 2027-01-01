import { expect, test } from "vitest";
import type { Config, Session, SessionModel, SessionSummary } from "./types";
import { blockingRun, cacheLife, coldTokens, warmEvery } from "./runs";

const config = (provider: string, parallel = 1) =>
  ({ model: { provider }, server: { parallel } }) as unknown as Config;
const sessions = [{ id: "b", title: "Budget" }] as SessionSummary[];
const running = { state: "running" };

test("another run blocks the conversation on screen only once every place is taken", () => {
  // A service takes several conversations, a local model as many as its server has slots.
  expect(blockingRun({ b: running }, sessions, "a", config("api"))).toBeNull();
  const four = { b: running, c: running, d: running, e: running };
  expect(blockingRun(four, sessions, "a", config("api"))?.id).toBe("b");
  expect(blockingRun({ b: running }, sessions, "a", config("local", 2))).toBeNull();
  for (const slots of [1, 0]) {
    expect(blockingRun({ b: running }, sessions, "a", config("local", slots))).toEqual({
      id: "b",
      title: "Budget",
    });
  }
  // Finished or failed runs take no place.
  expect(blockingRun({ b: { state: "done" } }, sessions, "a", config("local"))).toBeNull();
  // The run of the conversation on screen is its own business, not a reason to wait.
  expect(blockingRun({ a: running }, sessions, "a", config("local"))).toBeNull();
  expect(blockingRun({ x: running }, sessions, "a", config("local"))?.title).toBe(
    "une autre conversation",
  );
});

test("a heavy Claude conversation left for an hour is worth a summary first", () => {
  const session = (tokens?: number) =>
    ({ updated_at: 0, claude: tokens === undefined ? null : { tokens } }) as Session;
  const hour = 60 * 60_000;
  expect(coldTokens(session(200_000), hour + 1)).toBe(200_000);
  // Still in the cache, light, or held by another model.
  expect(coldTokens(session(200_000), hour - 1)).toBe(0);
  expect(coldTokens(session(20_000), 2 * hour)).toBe(0);
  expect(coldTokens(session(), 2 * hour)).toBe(0);
  expect(coldTokens(null, hour)).toBe(0);
  // Read again during the pause.
  const warm = { ...session(200_000), warmed_at: hour };
  expect(coldTokens(warm, 2 * hour - 1)).toBe(0);
  expect(coldTokens(warm, 2 * hour + 1)).toBe(200_000);
});

test("a conversation on a service does not wait for one on this computer", () => {
  const own = { profile: "p" } as SessionModel;
  expect(blockingRun({ b: running }, sessions, "a", config("local"), own)).toBeNull();
  const away = [{ ...sessions[0], choice: own }];
  expect(blockingRun({ b: running }, away, "a", config("local"))).toBeNull();
});

test("each kind of service keeps its cache its own time, this computer without end", () => {
  const own = (profile: object, provider = "api") =>
    ({
      model: { provider, active_profile: "p", profiles: [{ id: "p", ...profile }] },
    }) as unknown as Config;
  const minutes = (config: Config) => (cacheLife(config) ?? 0) / 60_000;
  const base_url = "https://api.example.com/v1";
  expect(minutes(own({ model: "claude-opus", base_url }))).toBe(5);
  expect(minutes(own({ model: "qwen3", base_url: "https://openrouter.ai/api/v1" }))).toBe(5);
  expect(minutes(own({ model: "qwen3", base_url }))).toBe(60);
  expect(minutes(own({ model: "deepseek-flash", base_url }))).toBe(24 * 60);
  expect(minutes(own({ model: "gpt", base_url }))).toBe(60);
  expect(minutes(own({ model: "opus", base_url: "claude-code:" }))).toBe(60);
  expect(cacheLife(own({ model: "gpt", base_url: "http://localhost:1234/v1" }))).toBeNull();
  expect(cacheLife(own({}, "local"))).toBeNull();
  // Only Claude Code and the caches asked for can be kept during a pause.
  expect(warmEvery(own({ model: "opus", base_url: "claude-code:" }))).toBe(55);
  expect(warmEvery(own({ model: "claude-opus", base_url }))).toBe(4);
  expect(warmEvery(own({ model: "gpt", base_url }))).toBeNull();
  expect(warmEvery(own({ model: "gpt", base_url: "codex:" }))).toBeNull();
  expect(warmEvery(own({}, "local"))).toBeNull();
});
