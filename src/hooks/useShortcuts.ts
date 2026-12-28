import { useEffect, useRef } from "react";

/** Runs `actions[key]` on Cmd or Ctrl + key; the keys are lower case. */
export function useShortcuts(actions: Record<string, (event: KeyboardEvent) => void>) {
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
      event.preventDefault();
      // An open dialog owns the keyboard: a shortcut behind it would change state it then overwrites.
      if (document.querySelector('[role="dialog"]')) return;
      latest.current[key](event);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
