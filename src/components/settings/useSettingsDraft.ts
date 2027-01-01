import { useEffect, useRef, useState } from "react";
import type { Config } from "../../lib/types";
import { errorMessage } from "../../lib/api";

/**
 * A copy of the configuration being edited: its save, also with Ctrl+S,
 * and the restart of the local server that some changes need.
 */
export function useSettingsDraft(
  config: Config,
  onSave: (config: Config) => Promise<{ config: Config; restart: boolean }>,
  onRestartServer: () => Promise<unknown>,
) {
  const [draft, setDraft] = useState<Config>(() => structuredClone(config));
  const latest = useRef(draft);
  latest.current = draft;
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const dirty = JSON.stringify(draft) !== JSON.stringify(config);
  const [restart, setRestart] = useState(false);
  const [restarting, setRestarting] = useState(false);
  const [savedTick, setSavedTick] = useState(0);

  // "Enregistré" stays three seconds, or until the next edit.
  useEffect(() => {
    if (savedTick === 0) return;
    const timer = window.setTimeout(() => setSavedTick(0), 3000);
    return () => window.clearTimeout(timer);
  }, [savedTick]);

  /** Whether all is stored, with nothing left to do here: no restart, nothing typed meanwhile. */
  const save = async (): Promise<boolean> => {
    if (saving || !dirty) return false;
    let done = false;
    const sent = JSON.stringify(draft);
    setSaving(true);
    setError(null);
    try {
      const result = await onSave(draft);
      // Take the stored values only if nothing was typed while saving.
      setDraft((current) =>
        JSON.stringify(current) === sent ? structuredClone(result.config) : current,
      );
      setRestart((value) => value || result.restart);
      setSavedTick((value) => value + 1);
      done = !restart && !result.restart && JSON.stringify(latest.current) === sent;
    } catch (cause) {
      setError(errorMessage(cause));
    }
    setSaving(false);
    return done;
  };

  const restartServer = async () => {
    setRestarting(true);
    setError(null);
    try {
      await onRestartServer();
      setRestart(false);
    } catch (cause) {
      setError(errorMessage(cause));
    }
    setRestarting(false);
  };

  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        void saveRef.current();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return {
    draft,
    setDraft,
    dirty,
    saving,
    error,
    restart,
    restarting,
    saved: savedTick > 0 && !dirty,
    save,
    restartServer,
  };
}
