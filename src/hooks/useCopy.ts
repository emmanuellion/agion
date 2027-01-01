import { useEffect, useRef, useState } from "react";

/** Copies a text, and says for a moment whether it did: the clipboard can refuse. */
export function useCopy(text: string) {
  const [outcome, setOutcome] = useState<"copied" | "failed" | null>(null);
  const timer = useRef<number>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  const copy = async () => {
    const copied = await navigator.clipboard.writeText(text).then(
      () => true,
      () => false,
    );
    setOutcome(copied ? "copied" : "failed");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setOutcome(null), copied ? 1500 : 4000);
  };
  return { copied: outcome === "copied", failed: outcome === "failed", copy };
}
