import { useEffect, useState } from "react";
import { api } from "../lib/api";
import { periodTotals } from "../lib/usage";
import type { UsageSummary } from "../lib/types";

/** What the day consumed on a connection: tokens, and what it cost when prices are known. */
export interface TodayUsage {
  tokens: number;
  requests: number;
  cost: { amount: number; currency: string } | null;
}

/** Reads the usage of the day for a connection ("local" for the model installed here). */
export function useTodayUsage(profileId: string | null, tick: number): TodayUsage | null {
  const [today, setToday] = useState<TodayUsage | null>(null);
  useEffect(() => {
    if (!profileId) {
      setToday(null);
      return;
    }
    let current = true;
    api
      .getApiUsage(profileId)
      .then((summary) => {
        if (current) setToday(todayOf(summary));
      })
      .catch(() => current && setToday(null));
    return () => {
      current = false;
    };
  }, [profileId, tick]);
  return today;
}

/** The day's counters of a connection, as the sidebar shows them. */
export function todayOf(summary: UsageSummary): TodayUsage {
  const { counters, cost } = periodTotals(summary, "today");
  return {
    tokens: counters.input + counters.cached + counters.output,
    requests: counters.requests,
    cost: cost === null ? null : { amount: cost, currency: summary.reference?.currency ?? "USD" },
  };
}
