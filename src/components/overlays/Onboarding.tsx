import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Check } from "lucide-react";
import type { Config, ModelCandidate } from "../../lib/types";
import { errorMessage } from "../../lib/api";
import { cn, formatBytes } from "../../lib/format";
import { Dialog } from "../ui/Dialog";

interface Props {
  config: Config;
  models: ModelCandidate[];
  onComplete: (modelPath: string, workspace: string) => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onDismiss: () => void;
  onUseApi: () => void;
}

/** First launch: pick a local model file and the folder the agent works in. */
export function Onboarding({
  config,
  models,
  onComplete,
  onRefreshModels,
  onDismiss,
  onUseApi,
}: Props) {
  const [modelPath, setModelPath] = useState(config.model_path ?? models[0]?.path ?? "");
  const [workspace, setWorkspace] = useState(config.agent.workspace);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const browse = async (directory: boolean, apply: (path: string) => void) => {
    const picked = await open({
      multiple: false,
      directory,
      filters: directory ? undefined : [{ name: "Modèle GGUF", extensions: ["gguf"] }],
    });
    if (typeof picked === "string") apply(picked);
  };

  const launch = async () => {
    setBusy(true);
    setError(null);
    try {
      await onComplete(modelPath.trim(), workspace.trim());
    } catch (cause) {
      setError(errorMessage(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog label="Configuration d'Agion" onClose={onDismiss} className="onboarding">
      <h1>Configurer Agion</h1>
      <p className="onboarding__lead">
        Agion fait tourner un modèle sur cet ordinateur et lui donne accès à un dossier. Deux choix
        suffisent pour commencer.
      </p>

      <section>
        <h2>1. Le modèle</h2>
        <p className="hint">Un fichier .gguf, chargé par llama.cpp.</p>
        {models.length > 0 && (
          <ul className="choices">
            {models.slice(0, 5).map((model) => (
              <li key={model.path}>
                <button
                  type="button"
                  className={cn("choice", modelPath === model.path && "is-selected")}
                  onClick={() => setModelPath(model.path)}
                  title={model.path}
                >
                  <span className="choice__name">{model.name}</span>
                  <span className="choice__meta">
                    {formatBytes(model.size)}, {model.source}
                  </span>
                  {modelPath === model.path && <Check size={14} aria-hidden />}
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="field-row">
          <input
            value={modelPath}
            placeholder="/chemin/vers/modele.gguf"
            aria-label="Chemin du modèle"
            onChange={(event) => setModelPath(event.target.value)}
          />
          <button type="button" className="button" onClick={() => void browse(false, setModelPath)}>
            Parcourir
          </button>
        </div>
        <p className="hint">
          {models.length === 0 && "Aucun .gguf trouvé dans Téléchargements, Bureau ou Documents. "}
          <button type="button" className="link" onClick={() => void onRefreshModels()}>
            Chercher à nouveau
          </button>
          {" ou "}
          <button type="button" className="link" onClick={onUseApi}>
            utiliser une API à la place
          </button>
          .
        </p>
      </section>

      <section>
        <h2>2. L'espace de travail</h2>
        <p className="hint">
          Le dossier où l'agent lit et écrit. Il ne sort pas de ce dossier sans ton accord.
        </p>
        <div className="field-row">
          <input
            value={workspace}
            aria-label="Espace de travail"
            onChange={(event) => setWorkspace(event.target.value)}
          />
          <button type="button" className="button" onClick={() => void browse(true, setWorkspace)}>
            Choisir
          </button>
        </div>
      </section>

      {error && (
        <div className="notice notice--error" role="alert">
          {error}
        </div>
      )}

      <div className="dialog__actions">
        <button type="button" className="button" onClick={onDismiss}>
          Plus tard
        </button>
        <button
          type="button"
          className="button button--primary"
          onClick={() => void launch()}
          disabled={busy || !modelPath.trim() || !workspace.trim()}
        >
          {busy ? "Démarrage du modèle" : "Démarrer le modèle"}
        </button>
      </div>
    </Dialog>
  );
}
