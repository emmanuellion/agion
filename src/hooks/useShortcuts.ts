import { useEffect, useRef } from "react";

/** Runs `actions[key]` on Cmd or Ctrl + key; the keys are lower case. */
export function useShortcuts(actions: Record<string, () => void>) {
  // The listener reads the latest actions, so it is added once.
  const latest = useRef(actions);
  useEffect(() => {
    latest.current = actions;
  });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey)) return;
      const key = event.key.toLowerCase();
      if (!Object.hasOwn(latest.current, key)) return;
      latest.current[key]();
      event.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
