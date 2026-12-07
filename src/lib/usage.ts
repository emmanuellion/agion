import type { ApiCredit, ModelPrice, SessionCost, UsageCounters, UsageSummary } from "./types";

export type Period = "today" | "month" | "total" | "since_reference";

const NOTHING: UsageCounters = { requests: 0, input: 0, cached: 0, output: 0 };

/** Cost of some tokens at a price given per million. */
export function cost(counters: UsageCounters, price: ModelPrice): number {
  return (
    (counters.input * price.input +
      counters.cached * (price.cached ?? price.input) +
      counters.output * price.output) /
    1_000_000
  );
}

/**
 * What every model of a connection consumed over a period. `cost` is null
 * when nothing that was consumed has a price; `unpriced` names the models
 * left out of it.
 */
export function periodTotals(
  summary: UsageSummary,
  period: Period,
): { counters: UsageCounters; cost: number | null; unpriced: string[] } {
  const counters = { ...NOTHING };
  const unpriced: string[] = [];
  let priced: number | null = null;
  for (const model of summary.models) {
    const used = model[period] ?? NOTHING;
    counters.requests += used.requests;
    counters.input += used.input;
    counters.cached += used.cached;
    counters.output += used.output;
    if (used.input + used.cached + used.output === 0) continue;
    if (model.price) priced = (priced ?? 0) + cost(used, model.price);
    else unpriced.push(model.model);
  }
  return { counters, cost: priced, unpriced };
}

/** What is left on the account, and how far that figure can be trusted. */
export type Remaining =
  | { kind: "service"; amount: number; currency: string }
  | {
      kind: "estimate";
      amount: number;
      currency: string;
      spent: number;
      /** True when the service counted what was spent, false when prices did. */
      exact: boolean;
      /** Models consumed since the statement that have no price: not deducted. */
      unpriced: string[];
    }
  | { kind: "unknown" };

/** From the service when it tells, else from the amount the user entered. */
export function remaining(summary: UsageSummary, credit: ApiCredit | null): Remaining {
  if (credit?.remaining != null) {
    return { kind: "service", amount: credit.remaining, currency: credit.currency };
  }
  const reference = summary.reference;
  if (!reference) return { kind: "unknown" };
  // The service's own count of what was spent beats a price list.
  if (credit?.spent != null && reference.spent != null) {
    const spent = Math.max(0, credit.spent - reference.spent);
    return {
      kind: "estimate",
      amount: reference.amount - spent,
      currency: reference.currency,
      spent,
      exact: true,
      unpriced: [],
    };
  }
  const since = periodTotals(summary, "since_reference");
  const spent = since.cost ?? 0;
  return {
    kind: "estimate",
    amount: reference.amount - spent,
    currency: reference.currency,
    spent,
    exact: false,
    unpriced: since.unpriced,
  };
}

/** Credit under which the user is warned, when they set no threshold of their own. */
export const DEFAULT_ALERT = 1;

/** True when what is left is at or under the threshold. An unknown credit is never low. */
export function isLow(left: Remaining, alertBelow: number | null | undefined): boolean {
  return left.kind !== "unknown" && left.amount <= (alertBelow ?? DEFAULT_ALERT);
}

/** « 12,34 $US », with more decimals for the small sums a few calls cost. */
export function formatMoney(amount: number, currency: string): string {
  const digits = amount !== 0 && Math.abs(amount) < 1 ? 4 : 2;
  try {
    return new Intl.NumberFormat("fr-FR", {
      style: "currency",
      currency,
      minimumFractionDigits: 2,
      maximumFractionDigits: digits,
    }).format(amount);
  } catch {
    // Not a currency code Intl knows: the amount, then the code as typed.
    return `${amount.toFixed(digits)} ${currency}`;
  }
}

/** « 950 », « 12,7 k », « 3,4 M » : a token count that fits a table cell. */
export function formatTokens(count: number): string {
  return new Intl.NumberFormat("fr-FR", { notation: "compact", maximumFractionDigits: 1 }).format(
    count,
  );
}

/**
 * The cost of a conversation as the activity panel shows it; null when none
 * of its calls was counted (a local model, or a conversation older than the count).
 */
export function sessionCostFigure(
  cost: SessionCost | null,
): { value: string; title: string } | null {
  if (!cost?.counted) return null;
  const where = "Réglages, Modèles";
  if (cost.amounts.length === 0) {
    return {
      value: "Prix à renseigner",
      title: `Renseigne les prix du modèle dans ${where} pour chiffrer cette conversation.`,
    };
  }
  const missing = cost.unpriced.length
    ? ` Sans prix, donc non comptés : ${cost.unpriced.join(", ")}.`
    : "";
  return {
    value: cost.amounts.map((item) => formatMoney(item.amount, item.currency)).join(" + "),
    title: `Coût des appels de cette conversation, aux prix renseignés dans ${where}.${missing}`,
  };
}
