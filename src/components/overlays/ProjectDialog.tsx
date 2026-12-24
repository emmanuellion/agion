import { useState } from "react";
import type { ProjectConfig } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { Dialog } from "../ui/Dialog";

interface Props {
  /** Current settings; a collection never set up has only its name. */
  project: ProjectConfig;
  /** Folder used when the project names none. */
  defaultWorkspace: string;
  onSave: (project: ProjectConfig) => Promise<void>;
  /** Takes the conversations out of the project and forgets its settings. */
  onDissolve: () => void;
  onClose: () => void;
}

/** Name, instructions and folder shared by the conversations of a project. */
export function ProjectDialog({ project, defaultWorkspace, onSave, onDissolve, onClose }: Props) {
  const [draft, setDraft] = useState(project);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const set = (patch: Partial<ProjectConfig>) => setDraft((current) => ({ ...current, ...patch }));

  const pick = async () => {
    try {
      const picked = await api.pickFolder();
      if (picked) set({ workspace: picked });
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  const save = async () => {
    setBusy(true);
    setError(null);
    try {
      await onSave({ ...draft, name: draft.name.trim(), workspace: draft.workspace.trim() });
      onClose();
    } catch (cause) {
      setError(errorMessage(cause));
      setBusy(false);
    }
  };

  return (
    <Dialog label={`Projet « ${project.name} »`} onClose={onClose} className="project">
      <h2>Projet</h2>
      <p className="project__lead">
        Ses conversations partagent ces instructions et ce dossier, en plus de tes instructions
        personnelles.
      </p>

      <label className="field">
        <span className="field__label">Nom</span>
        <input
          value={draft.name}
          maxLength={60}
          onChange={(event) => set({ name: event.target.value })}
        />
      </label>

      <label className="field">
        <span className="field__label">Instructions du projet</span>
        <textarea
          rows={6}
          maxLength={8000}
          value={draft.instructions}
          autoFocus
          placeholder="Context, vocabulaire, format attendu. Par exemple : « Clients de l'agence. Vouvoie toujours et signe Marie. »"
          onChange={(event) => set({ instructions: event.target.value })}
        />
      </label>

      <div className="field">
        <span className="field__label">Dossier de travail</span>
        <div className="field-row">
          <input
            value={draft.workspace}
            spellCheck={false}
            placeholder={defaultWorkspace}
            aria-label="Dossier de travail du projet"
            onChange={(event) => set({ workspace: event.target.value })}
          />
          <button type="button" className="button" onClick={() => void pick()}>
            Choisir
          </button>
        </div>
        <span className="hint">Vide : le dossier par défaut des réglages.</span>
      </div>

      {error && (
        <div className="notice notice--error" role="alert">
          {error}
        </div>
      )}

      <div className="dialog__actions">
        <button
          type="button"
          className="button button--quiet-danger project__dissolve"
          onClick={onDissolve}
        >
          Défaire le projet
        </button>
        <button type="button" className="button" onClick={onClose}>
          Annuler
        </button>
        <button
          type="button"
          className="button button--primary"
          onClick={() => void save()}
          disabled={busy || !draft.name.trim()}
        >
          Enregistrer
        </button>
      </div>
    </Dialog>
  );
}
