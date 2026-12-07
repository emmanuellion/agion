import { expect, test } from "vitest";
import type { Config, SessionSummary } from "./types";
import { MAX_API_RUNS, blockingRun, runCapacity } from "./runs";

const config = (provider: string, parallel = 1) =>
  ({ model: { provider }, server: { parallel } }) as unknown as Config;
const sessions = [{ id: "b", title: "Budget" }] as SessionSummary[];
const running = { state: "running" };

test("an API takes several conversations, a local model as many as its server has slots", () => {
  expect(runCapacity(config("api"))).toBe(MAX_API_RUNS);
  expect(runCapacity(config("local"))).toBe(1);
  expect(runCapacity(config("local", 3))).toBe(3);
  expect(runCapacity(config("local", 0))).toBe(1);
});

test("another run blocks the conversation on screen only once every place is taken", () => {
  // Room left: the conversation on screen can start too.
  expect(blockingRun({ b: running }, sessions, "a", 4)).toBeNull();
  expect(blockingRun({ b: running }, sessions, "a", 1)).toEqual({ id: "b", title: "Budget" });
  // Finished or failed runs take no place.
  expect(blockingRun({ b: { state: "done" } }, sessions, "a", 1)).toBeNull();
  // The run of the conversation on screen is its own business, not a reason to wait.
  expect(blockingRun({ a: running }, sessions, "a", 1)).toBeNull();
  expect(blockingRun({ x: running }, sessions, "a", 1)?.title).toBe("une autre conversation");
});
