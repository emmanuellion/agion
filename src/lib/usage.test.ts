import { expect, test } from "vitest";
import type { ModelUsage, UsageCounters, UsageSummary } from "./types";
import {
  cost,
  formatMoney,
  formatTokens,
  isLow,
  periodTotals,
  remaining,
  sessionCostFigure,
  sessionTokens,
} from "./usage";

const none: UsageCounters = { requests: 0, input: 0, cached: 0, output: 0 };
const model = (patch: Partial<ModelUsage>): ModelUsage => ({
  model: "flash",
  today: none,
  month: none,
  total: none,
  since_reference: null,
  price: null,
  ...patch,
});
const million: UsageCounters = {
  requests: 3,
  input: 1_000_000,
  cached: 2_000_000,
  output: 500_000,
};

test("cached tokens cost their own price, or the input price without one", () => {
  expect(cost(million, { input: 2, cached: 0.5, output: 8 })).toBeCloseTo(2 + 1 + 4);
  expect(cost(million, { input: 2, cached: null, output: 8 })).toBeCloseTo(2 + 4 + 4);
});

test("a period adds every model, and names the ones consumed without a price", () => {
  const summary: UsageSummary = {
    reference: null,
    models: [
      model({ model: "flash", month: million, price: { input: 2, cached: null, output: 8 } }),
      model({ model: "pro", month: { requests: 1, input: 10, cached: 0, output: 5 } }),
      model({ model: "idle", price: { input: 1, cached: null, output: 1 } }),
    ],
  };
  const month = periodTotals(summary, "month");
  expect(month.counters).toEqual({
    requests: 4,
    input: 1_000_010,
    cached: 2_000_000,
    output: 500_005,
  });
  expect(month.cost).toBeCloseTo(10);
  expect(month.unpriced).toEqual(["pro"]);
  // Nothing consumed today: no cost to show, and no model to complain about.
  expect(periodTotals(summary, "today")).toEqual({ counters: none, cost: null, unpriced: [] });
});

test("the service's balance wins over an entered amount", () => {
  const summary: UsageSummary = {
    models: [],
    reference: { amount: 5, currency: "EUR", at: 1, spent: null },
  };
  const credit = { remaining: 12.34, currency: "USD", spent: null, source: "DeepSeek" };
  expect(remaining(summary, credit)).toEqual({ kind: "service", amount: 12.34, currency: "USD" });
  expect(remaining({ models: [], reference: null }, null)).toEqual({ kind: "unknown" });
});

test("an entered amount loses what the service says was spent since", () => {
  const summary: UsageSummary = {
    models: [model({ since_reference: million })],
    reference: { amount: 10, currency: "USD", at: 1, spent: 3 },
  };
  const credit = { remaining: null, currency: "USD", spent: 4.5, source: "OpenRouter" };
  expect(remaining(summary, credit)).toEqual({
    kind: "estimate",
    amount: 8.5,
    currency: "USD",
    spent: 1.5,
    exact: true,
    unpriced: [],
  });
});

test("without the service's count, prices do the sum and unpriced models are named", () => {
  const summary: UsageSummary = {
    models: [
      model({ since_reference: million, price: { input: 2, cached: 0.5, output: 8 } }),
      model({ model: "pro", since_reference: { requests: 1, input: 9, cached: 0, output: 9 } }),
    ],
    reference: { amount: 10, currency: "EUR", at: 1, spent: null },
  };
  const left = remaining(summary, null);
  expect(left).toMatchObject({
    kind: "estimate",
    currency: "EUR",
    exact: false,
    unpriced: ["pro"],
  });
  expect(left.kind === "estimate" && left.amount).toBeCloseTo(3);
});

test("money and tokens are written the French way, small sums with more decimals", () => {
  expect(formatMoney(12.345, "EUR").replace(/\s/g, " ")).toBe("12,35 €");
  expect(formatMoney(0.0123, "EUR").replace(/\s/g, " ")).toBe("0,0123 €");
  expect(formatMoney(3, "pas une devise")).toBe("3.00 pas une devise");
  expect(formatTokens(950)).toBe("950");
  expect(formatTokens(12_700).replace(/\s/g, " ")).toBe("12,7 k");
});

test("a conversation shows its cost, asks for prices, or shows nothing", () => {
  expect(sessionCostFigure(null)).toBeNull();
  expect(sessionCostFigure({ models: [], amounts: [], unpriced: [], counted: false })).toBeNull();
  expect(
    sessionCostFigure({ models: [], amounts: [], unpriced: ["flash"], counted: true })?.value,
  ).toBe("Prix à renseigner");
  const both = sessionCostFigure({
    models: [],
    amounts: [
      { currency: "EUR", amount: 6 },
      { currency: "USD", amount: 1.5 },
    ],
    unpriced: ["pro"],
    counted: true,
  });
  expect(both?.value.replace(/\s/g, " ")).toBe("6,00 € + 1,50 $US");
  expect(both?.title).toContain("non comptés : pro");
});

test("a credit is low at or under the threshold, the default one without a choice", () => {
  const left = (amount: number) => ({ kind: "service", amount, currency: "USD" }) as const;
  expect(isLow(left(1), null)).toBe(true);
  expect(isLow(left(1.01), undefined)).toBe(false);
  expect(isLow(left(4), 5)).toBe(true);
  expect(isLow(left(0.5), 0)).toBe(false);
  expect(isLow({ kind: "unknown" }, 100)).toBe(false);
});

test("the tokens of a conversation come from the source that saw the most", () => {
  const model = { requests: 2, input: 100, cached: 300, output: 40 };
  const cost = {
    models: [
      { model: "a", ...model },
      { model: "b", ...model },
    ],
    amounts: [],
    unpriced: ["a", "b"],
    counted: true,
  };
  const usage = (prompt_tokens: number) => ({
    prompt_tokens,
    completion_tokens: 40,
    total_tokens: prompt_tokens + 40,
    cached_tokens: 300,
  });
  // During a run, the conversation is behind the ledger.
  expect(sessionTokens(cost, usage(400))).toEqual({
    requests: 4,
    input: 200,
    cached: 600,
    output: 80,
  });
  // A local model, or calls older than the ledger: only the conversation knows.
  expect(sessionTokens(cost, usage(5000)).input).toBe(4700);
  expect(sessionTokens(null, usage(400))).toMatchObject({ input: 100, cached: 300, output: 40 });
});
