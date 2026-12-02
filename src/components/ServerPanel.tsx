import { useEffect, useRef, useState } from "react";
import {
  FolderOpen,
  Loader2,
  Play,
  RefreshCw,
  RotateCw,
  ScrollText,
  Settings,
  Square,
  X,
} from "lucide-react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { AppInfo, Config, ServerStatus } from "../types";
import { api, errorMessage } from "../api";
import { cn, formatNumber, modelDisplayName } from "../helpers";

interface Props {
  status: ServerStatus;
  config: Config;
  appInfo: AppInfo | null;
  onClose: () => void;
  onOpenSettings: () => void;
}

export function ServerPanel({ status, config, appInfo, onClose, onOpenSettings }: Props) {
  const [logs, setLogs] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const logRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    let alive = true;
    const load = async () => {
      try {
        const text = await api.serverLogs(300);
        if (alive) setLogs(text);
      } catch {
        /* server may not have a log yet */
      }
    };
    void load();
    const id = window.setInterval(load, 2000);
    return () => {
      alive = false;
      window.clearInterval(id);
    };
  }, []);

  useEffect(() => {
    const el = logRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [logs]);

  const run = async (action: "start" | "stop" | "restart") => {
    setBusy(action);
    setError(null);
    try {
      if (action === "start") await api.serverStart();
      else if (action === "stop") await api.serverStop();
      else await api.serverRestart();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(null);
    }
  };

  const stateLabel =
    status.state === "running"
      ? "Serveur prêt"
      : status.state === "starting"
        ? "Démarrage en cours"
        : status.state === "error"
          ? "Erreur"
          : "Arrêté";

  const reveal = async (path: string | null | undefined) => {
    if (!path) return;
    try {
      await revealItemInDir(path);
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  return (
    <div className="overlay overlay--drawer" onClick={onClose} role="dialog" aria-modal="true">
      <aside className="server-panel" onClick={(event) => event.stopPropagation()}>
        <header className="server-panel__header">
          <div>
            <h2>Serveur llama.cpp</h2>
            <p>Olala tourne en local, sur ce Mac.</p>
          </div>
          <button type="button" className="icon-button" onClick={onClose} aria-label="Fermer">
            <X size={18} />
          </button>
        </header>

        <div className="server-panel__body">
          <div className={cn("server-status", `is-${status.state}`)}>
            <span className={cn("status-dot", `is-${status.state}`)} />
            <div className="server-status__text">
              <div className="server-status__label">{stateLabel}</div>
              <div className="server-status__detail">
                {status.state === "running" && status.port
                  ? `127.0.0.1:${status.port} · ${formatNumber(status.ctx)} tokens de contexte`
                  : status.model
                    ? modelDisplayName(status.model)
                    : "Aucun modèle chargé"}
              </div>
            </div>
            {status.state === "starting" && <Loader2 size={18} className="spin" />}
          </div>

          {(error || status.error) && (
            <div className="alert alert--error">
              <div className="alert__title">Le serveur n'a pas pu démarrer</div>
              <pre>{error || status.error}</pre>
            </div>
          )}

          <div className="server-actions">
            {status.state === "running" || status.state === "starting" ? (
              <button
                type="button"
                className="button"
                onClick={() => void run("stop")}
                disabled={busy !== null}
              >
                {busy === "stop" ? <Loader2 size={15} className="spin" /> : <Square size={14} />}
                Arrêter
              </button>
            ) : (
              <button
                type="button"
                className="button primary"
                onClick={() => void run("start")}
                disabled={busy !== null || !config.model_path}
              >
                {busy === "start" ? <Loader2 size={15} className="spin" /> : <Play size={15} />}
                Démarrer
              </button>
            )}
            <button
              type="button"
              className="button"
              onClick={() => void run("restart")}
              disabled={busy !== null || !config.model_path}
            >
              {busy === "restart" ? (
                <Loader2 size={15} className="spin" />
              ) : (
                <RotateCw size={15} />
              )}
              Redémarrer
            </button>
            <button type="button" className="button ghost" onClick={onOpenSettings}>
              <Settings size={15} />
              Réglages
            </button>
          </div>

          <div className="server-grid">
            <div>
              <span>Modèle</span>
              <strong>{modelDisplayName(config.model_path)}</strong>
            </div>
            <div>
              <span>Port</span>
              <strong>{status.port || config.server.port}</strong>
            </div>
            <div>
              <span>Contexte</span>
              <strong>{formatNumber(config.server.ctx)}</strong>
            </div>
            <div>
              <span>Couches GPU</span>
              <strong>{config.server.gpu_layers}</strong>
            </div>
            <div>
              <span>KV cache</span>
              <strong>{config.server.kv_cache_type}</strong>
            </div>
            <div>
              <span>Slots</span>
              <strong>{config.server.parallel}</strong>
            </div>
          </div>

          <div className="server-paths">
            <div>
              <span>Binaire</span>
              <code title={status.binary ?? appInfo?.server_binary ?? ""}>
                {status.binary ?? appInfo?.server_binary ?? "introuvable"}
              </code>
            </div>
            <div>
              <span>Journal</span>
              <code title={status.log_path ?? ""}>{status.log_path ?? "—"}</code>
              {status.log_path && (
                <button
                  type="button"
                  className="icon-button small"
                  onClick={() => void reveal(status.log_path)}
                  title="Afficher dans le Finder"
                >
                  <FolderOpen size={14} />
                </button>
              )}
            </div>
          </div>

          <div className="log-block">
            <div className="log-block__head">
              <span>
                <ScrollText size={14} /> Journal du serveur
              </span>
              <button
                type="button"
                className="icon-button small"
                onClick={() => void api.serverLogs(300).then(setLogs).catch(() => undefined)}
                title="Rafraîchir"
              >
                <RefreshCw size={14} />
              </button>
            </div>
            <pre ref={logRef}>{logs || "Aucune sortie pour le moment."}</pre>
          </div>
        </div>
      </aside>
    </div>
  );
}
