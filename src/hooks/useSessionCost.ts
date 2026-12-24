import { useEffect, useState } from "react";
import type { SessionCost } from "../lib/types";
import { api } from "../lib/api";

/** Tokens and cost of a conversation, asked again each time `revision` changes. */
export function useSessionCost(sessionId: string | null, revision: unknown): SessionCost | null {
  const [known, setKnown] = useState<{ id: string; cost: SessionCost } | null>(null);
  useEffect(() => {
    if (!sessionId) return;
    let current = true;
    api
      .getSessionCost(sessionId)
      .then((cost) => current && setKnown({ id: sessionId, cost }))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [sessionId, revision]);
  // The figures of another conversation are never shown, even for an instant.
  return known?.id === sessionId ? known.cost : null;
}
