import { useCallback, useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { AppInfo, Config, ModelCandidate, ServerStatus } from "../lib/types";
import { api, errorMessage } from "../lib/api";
import { serverActionAfterSave } from "../lib/serverAction";

/** What the backend holds and the whole window follows: settings, local server, models, update. */
export function useBackend(toast: (kind: "error" | "info", text: string) => void) {
  const [config, setConfig] = useState<Config | null>(null);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [server, setServer] = useState<ServerStatus | null>(null);
  const [models, setModels] = useState<ModelCandidate[]>([]);
  /** New version of Agion, downloaded and waiting for a restart. */
  const [update, setUpdate] = useState<string | null>(null);

  /** Reads everything once, and returns the conversations. */
  const load = useCallback(async () => {
    const [cfg, info, status, detected, list] = await Promise.all([
      api.getConfig(),
      api.getAppInfo(),
      api.serverStatus(),
      api.listModels(),
      api.listSessions(),
    ]);
    setConfig(cfg);
    setAppInfo(info);
    setServer(status);
    setModels(detected);
    return list;
  }, []);

  useEffect(() => {
    const subscription = listen<string>("agion://update", (event) => setUpdate(event.payload));
    // Announced while the window was away or loading.
    void api
      .updateReady()
      .then((version) => version && setUpdate(version))
      .catch(() => undefined);
    return () => void subscription.then((unlisten) => unlisten());
  }, []);

  // Server events are the fast path, the poll catches a missed one.
  useEffect(() => {
    const subscription = listen<ServerStatus>("agion://server", (event) =>
      setServer(event.payload),
    );
    const poll = window.setInterval(() => {
      void api
        .serverStatus()
        .then(setServer)
        .catch(() => undefined);
    }, 4000);
    return () => {
      void subscription.then((unlisten) => unlisten());
      window.clearInterval(poll);
    };
  }, []);

  // The backend renames a project's settings along with its conversations.
  const reloadConfig = useCallback(async () => setConfig(await api.getConfig()), []);
  // The agent changed the settings itself, the MCP servers for one: read them again.
  useEffect(() => {
    const subscription = listen("agion://config", () => void reloadConfig().catch(() => undefined));
    return () => void subscription.then((unlisten) => unlisten());
  }, [reloadConfig]);

  /** Saves a change made outside the settings dialog, and undoes it on failure. */
  const applyConfig = useCallback(
    async (change: (current: Config) => Config) => {
      if (!config) return;
      const next = change(config);
      setConfig(next);
      try {
        setConfig(await api.saveConfig(next));
      } catch (cause) {
        setConfig(config);
        toast("error", errorMessage(cause));
      }
    },
    [config, toast],
  );

  const saveSettings = useCallback(
    async (next: Config) => {
      const saved = await api.saveConfig(next);
      const action = serverActionAfterSave(config, saved, server?.state);
      setConfig(saved);
      void api.getAppInfo().then(setAppInfo);
      void api.listModels().then(setModels);
      if (action === "stop") {
        // Its model is gone: a restart could only fail, and it would keep the memory.
        void api
          .serverStop()
          .then((status) => {
            setServer(status);
            toast("info", "Serveur local arrêté : son model a été retiré.");
          })
          .catch((cause) => toast("error", errorMessage(cause)));
      }
      // The settings dialog stays open and shows both messages itself.
      return { config: saved, restart: action === "restart" };
    },
    [config, server?.state, toast],
  );

  /** Starts the local server on another file. False when it could not, which is said. */
  const loadLocal = async (next: Config, busy: boolean): Promise<boolean> => {
    // The server holds one model: changing it would cut the answers being written.
    if (busy) {
      toast("error", "Une conversation génère encore. Attends sa fin pour changer de model local.");
      return false;
    }
    try {
      setConfig(await api.saveConfig(next));
      void api.getAppInfo().then(setAppInfo);
      setServer(await api.serverRestart());
      return true;
    } catch (cause) {
      toast("error", errorMessage(cause));
      return false;
    }
  };

  return {
    config,
    setConfig,
    appInfo,
    server,
    models,
    update,
    load,
    reloadConfig,
    applyConfig,
    saveSettings,
    loadLocal,
    setServer,
    setModels,
    setAppInfo,
  };
}
