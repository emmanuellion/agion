import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type { Config, ServerStatus } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn, formatNumber, modelDisplayName } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

const STATE_LABELS: Record<string, string> = {
  running: "En marche",
  starting: "Chargement du modèle",
  error: "Arrêté sur une erreur",
  stopped: "Arrêté",
};

interface Props {
  status: ServerStatus;
  config: Config;
  onClose: () => void;
  onOpenSettings: () => void;
}

export function ServerPanel({ status, config, onClose, onOpenSettings }: Props) {
  const [logs, setLogs] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const logRef = useRef<HTMLPreElement>(null);

  useEffect(() => {
    let alive = true;
    const load = () =>
      api
        .serverLogs(300)
        .then((text) => alive && setLogs(text))
        .catch(() => undefined);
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

  const run = async (action: () => Promise<unknown>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(false);
    }
  };

  const active = status.state === "running" || status.state === "starting";
  const failure = error ?? status.error;
  const facts: Array<[string, string]> = [
    ["Modèle", modelDisplayName(config.model_path)],
    ["Adresse", status.port ? `127.0.0.1:${status.port}` : "Aucune"],
    ["Contexte", `${formatNumber(config.server.ctx)} tokens`],
    ["Couches sur le GPU", String(config.server.gpu_layers)],
    ["Cache KV", config.server.kv_cache_type],
  ];

  return (
    <Dialog label="Serveur local" onClose={onClose} placement="side" className="drawer">
      <header className="drawer__head">
        <h2>Serveur local</h2>
        <button type="button" className="icon-button" onClick={onClose} aria-label="Fermer">
          <X size={16} aria-hidden />
        </button>
      </header>

      <div className="drawer__body">
        <p className="server__state">
          <span className={cn("dot", `is-${status.state}`)} aria-hidden />
          {STATE_LABELS[status.state] ?? STATE_LABELS.stopped}
        </p>

        {failure && (
          <div className="notice notice--error" role="alert">
            <strong>Le serveur n'a pas démarré.</strong>
            <pre>{failure}</pre>
          </div>
        )}

        <div className="server__actions">
          {active ? (
            <button
              type="button"
              className="button"
              onClick={() => void run(api.serverStop)}
              disabled={busy}
            >
              Arrêter le serveur
            </button>
          ) : (
            <button
              type="button"
              className="button button--primary"
              onClick={() => void run(api.serverStart)}
              disabled={busy || !config.model_path}
              data-autofocus
            >
              Démarrer le serveur
            </button>
          )}
          <button
            type="button"
            className="button"
            onClick={() => void run(api.serverRestart)}
            disabled={busy || !config.model_path}
          >
            Redémarrer
          </button>
          <button type="button" className="link" onClick={onOpenSettings}>
            Modifier les paramètres
          </button>
        </div>

        <dl className="facts">
          {facts.map(([label, value]) => (
            <div key={label}>
              <dt>{label}</dt>
              <dd title={value}>{value}</dd>
            </div>
          ))}
        </dl>

        <div className="server__log-head">
          <h3>Journal</h3>
          {status.log_path && (
            <button
              type="button"
              className="link"
              onClick={() =>
                void revealItemInDir(status.log_path ?? "").catch((cause) =>
                  setError(errorMessage(cause)),
                )
              }
            >
              Afficher le fichier
            </button>
          )}
        </div>
        <pre className="server__log" ref={logRef}>
          {logs || "Le serveur n'a encore rien écrit."}
        </pre>
      </div>
    </Dialog>
  );
}
