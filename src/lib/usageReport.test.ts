import { expect, test } from "vitest";
import type { UsageReport } from "./types";
import { axisTop, cachedShare, lastDays, summarise, tokens, warmGain } from "./usageReport";

const line = (day: string, profile: string, project: string | null, cached = 900_000) => ({
  day,
  profile,
  model: "flash",
  project,
  requests: 1,
  input: 100_000,
  cached,
  output: 10_000,
});
const REPORT: UsageReport = {
  today: "2027-01-01",
  lines: [
    line("2026-12-01", "a", "old"),
    line("2026-12-31", "a", "agion"),
    line("2027-01-01", "a", "agion"),
    line("2027-01-01", "b", "", 0),
    line("2027-01-01", "local", null, 0),
  ],
  prices: [
    {
      profile: "a",
      model: "flash",
      price: { input: 1, cached: 0.1, output: 2 },
      currency: "USD",
    },
  ],
  warm: [
    { day: "2026-12-01", pings: 9, read: 9, resumed: 9, saved: 9 },
    { day: "2027-01-01", pings: 2, read: 400, resumed: 1, saved: 200 },
  ],
};

test("days follow each other over the end of a year and a change of hour", () => {
  expect(lastDays("2027-01-01", 3)).toEqual(["2026-12-30", "2026-12-31", "2027-01-01"]);
  expect(new Set(lastDays("2026-11-30", 90)).size).toBe(90);
});

test("a period adds up its days only, by project and by model", () => {
  const found = summarise(REPORT, 7);
  expect(found.days).toHaveLength(7);
  expect(tokens(found.whole.used)).toBe(2 * 1_010_000 + 2 * 110_000);
  expect(found.projects.map((group) => group.project)).toEqual(["agion", "", null]);
  expect(found.models.map((group) => group.profile)).toEqual(["a", "b", "local"]);
  expect(found.warm).toEqual({ pings: 2, read: 400, resumed: 1, saved: 200 });
  expect(summarise(REPORT, 90).projects).toHaveLength(4);
});

test("the cost and what the cache took off follow the prices, and say what has none", () => {
  const { whole, projects, models } = summarise(REPORT, 7);
  // Twice 0,10 sent, 0,09 read in the cache and 0,02 written.
  expect(whole.cost.get("USD")).toBeCloseTo(0.42);
  expect(whole.saved.get("USD")).toBeCloseTo(1.62);
  expect(whole.unpriced).toBe(true);
  expect(projects[0].unpriced).toBe(false);
  // The local model costs nothing: no price is missing.
  expect(models[2]).toMatchObject({ profile: "local", unpriced: false });
});

test("the share of the cache, the flame and the axis", () => {
  expect(cachedShare({ requests: 1, input: 1, cached: 3, output: 50 })).toBe(0.75);
  expect(cachedShare({ requests: 0, input: 0, cached: 0, output: 0 })).toBe(0);
  expect(warmGain({ read: 100, saved: 100 })).toBeGreaterThan(0);
  expect(warmGain({ read: 1000, saved: 100 })).toBeLessThan(0);
  expect([0, 7, 10, 23, 410].map(axisTop)).toEqual([1, 10, 10, 40, 500]);
});
