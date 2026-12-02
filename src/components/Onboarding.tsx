import { useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowRight,
  Check,
  FolderOpen,
  Globe2,
  HardDrive,
  Loader2,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import type { Config, ModelCandidate } from "../types";
import { errorMessage } from "../api";
import { formatBytes, modelDisplayName, truncate } from "../helpers";

interface Props {
  config: Config;
  models: ModelCandidate[];
  onComplete: (modelPath: string, workspace: string) => Promise<void>;
  onRefreshModels: () => Promise<void>;
  onDismiss: () => void;
  onUseApi: () => void;
}

export function Onboarding({
  config,
  models,
  onComplete,
  onRefreshModels,
  onDismiss,
  onUseApi,
}: Props) {
  const [modelPath, setModelPath] = useState(config.model_path ?? "");
  const [workspace, setWorkspace] = useState(config.agent.workspace);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [refreshing, setRefreshing] = useState(false);

  const pickModel = async () => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Modèle GGUF", extensions: ["gguf"] }],
    });
    if (typeof picked === "string") setModelPath(picked);
  };

  const pickWorkspace = async () => {
    const picked = await open({ multiple: false, directory: true });
    if (typeof picked === "string") setWorkspace(picked);
  };

  const refresh = async () => {
    setRefreshing(true);
    try {
      await onRefreshModels();
    } finally {
      setRefreshing(false);
    }
  };

  const launch = async () => {
    if (!modelPath.trim()) return;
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
    <div className="onboarding">
      <div className="onboarding__card">
        <button type="button" className="onboarding__skip" onClick={onDismiss} title="Plus tard">
          <X size={16} />
        </button>

        <div className="onboarding__intro">
          <div className="onboarding__brand">
            <img src="/icon.png" alt="" />
            <span>
              Agion<span className="brand-dot">.</span>
            </span>
          </div>
          <h1>
            Ton ordinateur,
            <br />
            avec un cerveau local.
          </h1>
          <p>
            Olala 7A1B tourne entièrement sur ta machine. Agion lui connecte tes fichiers,
            ta recherche web et des outils, sous ton contrôle.
          </p>
          <ul className="onboarding__features">
            <li>
              <ShieldCheck size={17} />
              <span>
                <strong>Confidentiel</strong>
                Aucune conversation n'est envoyée à un serveur distant.
              </span>
            </li>
            <li>
              <FolderOpen size={17} />
              <span>
                <strong>Fichiers</strong>
                Lire, écrire, modifier, déplacer et supprimer dans un espace dédié.
              </span>
            </li>
            <li>
              <Globe2 size={17} />
              <span>
                <strong>Web</strong>
                Rechercher et lire des pages, avec tes clés ou DuckDuckGo.
              </span>
            </li>
            <li>
              <HardDrive size={17} />
              <span>
                <strong>Maître chez toi</strong>
                Chaque action sensible attend ton autorisation.
              </span>
            </li>
          </ul>
          <div className="onboarding__footnote">
            Nécessite un fichier GGUF d'Olala (bf16 sur Apple Silicon, quantification sur CPU).
          </div>
        </div>

        <div className="onboarding__form">
          <div className="onboarding__step-label">
            <span>01</span>
            <div>
              <h2>Choisis le modèle</h2>
              <p>Le fichier .gguf que llama-server va charger.</p>
            </div>
          </div>

          <div className="path-input">
            <input
              value={modelPath}
              placeholder="/chemin/vers/Olala.gguf"
              onChange={(event) => setModelPath(event.target.value)}
            />
            <button type="button" className="button" onClick={() => void pickModel()}>
              <FolderOpen size={15} />
              Fichier
            </button>
          </div>

          <p className="hint">
            Agion importe automatiquement un .gguf trouvé dans Téléchargements,
            Bureau ou Documents. Garde le dossier extrait jusqu'au premier lancement.
          </p>
          <button type="button" className="link-button" onClick={onUseApi}>
            J'utilise déjà une API compatible OpenAI →
          </button>
          <div className="model-list__head">
            <span>
              Détectés ({models.length})
              {modelPath && (
                <span className="muted"> · {truncate(modelDisplayName(modelPath), 38)}</span>
              )}
            </span>
            <button
              type="button"
              className="link-button"
              onClick={() => void refresh()}
              disabled={refreshing}
            >
              {refreshing ? "Recherche…" : "Actualiser"}
            </button>
          </div>
          <div className="model-list model-list--compact">
            {models.length === 0 && (
              <div className="model-empty">
                Aucun .gguf détecté automatiquement. Choisis le fichier manuellement.
              </div>
            )}
            {models.slice(0, 5).map((model) => (
              <button
                type="button"
                key={model.path}
                className={`model-row ${modelPath === model.path ? "is-active" : ""}`}
                onClick={() => setModelPath(model.path)}
                title={model.path}
              >
                <span className="model-row__name">{model.name}</span>
                <span className="model-row__meta">{formatBytes(model.size)}</span>
                {modelPath === model.path && <Check size={15} />}
              </button>
            ))}
          </div>

          <div className="onboarding__step-label">
            <span>02</span>
            <div>
              <h2>Espace de travail</h2>
              <p>Le seul dossier que l'agent peut modifier sans te demander.</p>
            </div>
          </div>

          <div className="path-input">
            <input
              value={workspace}
              onChange={(event) => setWorkspace(event.target.value)}
            />
            <button type="button" className="button" onClick={() => void pickWorkspace()}>
              <FolderOpen size={15} />
              Dossier
            </button>
          </div>

          {error && <div className="alert alert--error">{error}</div>}

          <button
            type="button"
            className="button primary launch"
            onClick={() => void launch()}
            disabled={busy || !modelPath.trim()}
          >
            {busy ? <Loader2 size={17} className="spin" /> : <Sparkles size={17} />}
            {busy ? "Lancement du serveur…" : "Lancer Agion"}
            {!busy && <ArrowRight size={16} className="launch__arrow" />}
          </button>
          <p className="hint">
            Tu pourras changer le modèle, l'espace de travail et les approbations dans les
            réglages.
          </p>
        </div>
      </div>
    </div>
  );
}
