import { useEffect, useRef, useState } from "react";
import type { ApiProfile } from "../lib/types";
import { api } from "../lib/api";
import { formatMoney, isLow, remaining } from "../lib/usage";
import type { PushToast } from "./useToasts";

/** The credit as the sidebar shows it, under the name of the model. */
export interface CreditBadge {
  text: string;
  /** At or under the alert threshold. */
  low: boolean;
  title: string;
}

/**
 * Credit left on the connection in use. Read again each time `tick` changes:
 * a run ended, or the settings closed. A credit that turns low is said once.
 */
export function useCredit(
  profile: ApiProfile | undefined,
  tick: number,
  toast: PushToast,
): CreditBadge | null {
  const [badge, setBadge] = useState<CreditBadge | null>(null);
  // Connections already warned about: a low credit is not repeated after every run.
  const warned = useRef(new Set<string>());
  const id = profile?.id;
  const baseUrl = profile?.base_url;
  const apiKey = profile?.api_key;
  const name = profile?.name;

  useEffect(() => {
    if (!id || !baseUrl) {
      setBadge(null);
      return;
    }
    let current = true;
    Promise.all([
      api.getApiUsage(id),
      // A service that does not answer leaves the estimate from the statement, if there is one.
      api.fetchApiCredit(baseUrl, apiKey ?? "").catch(() => null),
    ])
      .then(([summary, credit]) => {
        if (!current) return;
        const left = remaining(summary, credit);
        if (left.kind === "unknown") {
          setBadge(null);
          return;
        }
        const amount = formatMoney(left.amount, left.currency);
        const estimated = left.kind === "estimate" && !left.exact;
        const low = isLow(left, summary.alert_below);
        setBadge({
          text: estimated ? `≈ ${amount}` : amount,
          low,
          title: low
            ? "Crédit bas. Le détail est dans les réglages du modèle."
            : estimated
              ? "Crédit restant, estimé depuis ton dernier relevé."
              : "Crédit restant.",
        });
        if (!low) warned.current.delete(id);
        else if (!warned.current.has(id)) {
          warned.current.add(id);
          toast("warning", `Crédit bas chez ${name || "ce service"} : il reste ${amount}.`);
        }
      })
      .catch(() => current && setBadge(null));
    return () => {
      current = false;
    };
  }, [id, baseUrl, apiKey, name, tick, toast]);

  return badge;
}
