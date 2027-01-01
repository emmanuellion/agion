import type { ModelPrice, UsageCounters, UsageReport } from "./types";
import { cost } from "./usage";

/** A sum per currency: they never add up together. */
export type Money = Map<string, number>;

/** What a day, a project or a model consumed. */
export interface Total {
  used: UsageCounters;
  /** Of what has a price. */
  cost: Money;
  /** What the cache took off, at the same prices. */
  saved: Money;
  /** Some of it has no price: the cost leaves it out. */
  unpriced: boolean;
}

export interface Group extends Total {
  key: string;
}

export interface ModelGroup extends Group {
  profile: string;
  model: string;
}

/** The model of this computer: counted, and free. */
export const LOCAL = "local";

const empty = (): Total => ({
  used: { requests: 0, input: 0, cached: 0, output: 0 },
  cost: new Map(),
  saved: new Map(),
  unpriced: false,
});

export const tokens = (used: UsageCounters) => used.input + used.cached + used.output;
/** All but what was read in the cache. */
export const fresh = (used: UsageCounters) => used.input + used.output;

/** Part of what was sent that came from the cache, from 0 to 1. */
export function cachedShare(used: UsageCounters): number {
  const sent = used.input + used.cached;
  return sent ? used.cached / sent : 0;
}

/** The last `count` days, the oldest first. */
export function lastDays(today: string, count: number): string[] {
  const end = Date.parse(`${today}T00:00:00Z`);
  return Array.from({ length: count }, (_, index) =>
    new Date(end - (count - 1 - index) * 86_400_000).toISOString().slice(0, 10),
  );
}

/** The last `count` days of the report: as a whole, by day, by project and by model. */
export function summarise(report: UsageReport, count: number) {
  const days = lastDays(report.today, count);
  const byDay = new Map(days.map((day) => [day, { key: day, ...empty() }]));
  const byProject = new Map<string | null, Group & { project: string | null }>();
  const byModel = new Map<string, ModelGroup>();
  const whole = empty();
  const id = (profile: string, model: string) => JSON.stringify([profile, model]);
  const prices = new Map(report.prices.map((known) => [id(known.profile, known.model), known]));

  for (const line of report.lines) {
    const day = byDay.get(line.day);
    if (!day) continue;
    const { profile, model, project } = line;
    const key = id(profile, model);
    if (!byModel.has(key)) byModel.set(key, { key, profile, model, ...empty() });
    if (!byProject.has(project))
      byProject.set(project, { key: JSON.stringify(project), project, ...empty() });
    const known = prices.get(key);
    for (const total of [whole, day, byProject.get(project)!, byModel.get(key)!]) {
      total.used.requests += line.requests;
      total.used.input += line.input;
      total.used.cached += line.cached;
      total.used.output += line.output;
      if (known) {
        add(total.cost, known.currency, cost(line, known.price));
        add(total.saved, known.currency, offByCache(line, known.price));
      } else if (profile !== LOCAL && tokens(line) > 0) {
        total.unpriced = true;
      }
    }
  }

  const warm = { pings: 0, read: 0, resumed: 0, saved: 0 };
  for (const day of report.warm) {
    if (!byDay.has(day.day)) continue;
    warm.pings += day.pings;
    warm.read += day.read;
    warm.resumed += day.resumed;
    warm.saved += day.saved;
  }
  const largest = (a: Group, b: Group) => tokens(b.used) - tokens(a.used);
  return {
    whole,
    days: [...byDay.values()],
    projects: [...byProject.values()].sort(largest),
    models: [...byModel.values()].sort(largest),
    warm,
  };
}

function add(money: Money, currency: string, amount: number) {
  money.set(currency, (money.get(currency) ?? 0) + amount);
}

function offByCache(used: UsageCounters, price: ModelPrice): number {
  return (used.cached * (price.input - (price.cached ?? price.input))) / 1_000_000;
}

/** A token read in the cache costs about a tenth of one sent again. */
const CACHE_RATE = 0.1;

/** Tokens at full price the flame spared, less what its own readings took. */
export function warmGain(warm: { read: number; saved: number }): number {
  return warm.saved * (1 - CACHE_RATE) - warm.read * CACHE_RATE;
}

/** The top of the axis: the first of 1, 2, 4, 5, 10… that holds the largest day. */
export function axisTop(largest: number): number {
  if (largest <= 0) return 1;
  const unit = 10 ** Math.floor(Math.log10(largest));
  return [1, 2, 4, 5, 10].map((step) => step * unit).find((top) => top >= largest)!;
}
