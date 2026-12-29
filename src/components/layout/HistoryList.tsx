import { useEffect, useState } from "react";
import type { BackupInfo } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";

const moment = new Intl.DateTimeFormat("fr-FR", {
  day: "numeric",
  month: "short",
  hour: "2-digit",
  minute: "2-digit",
});

function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** « notes.txt », « notes.txt et 2 autres ». */
function filesOf(entry: BackupInfo): string {
  const [first, ...rest] = entry.paths;
  if (!first) return "";
  if (rest.length === 0) return fileName(first);
  return `${fileName(first)} et ${rest.length} autre${rest.length > 1 ? "s" : ""}`;
}

interface Props {
  /** Changes when the agent may have touched files: the list is read again. */
  revision: number;
  /** Undoes one operation; the caller confirms first when later ones would be written over. */
  onUndo: (entry: BackupInfo) => void;
}

/** Every file operation of the agent that can still be undone, the most recent first. */
export function HistoryList({ revision, onUndo }: Props) {
  const [entries, setEntries] = useState<BackupInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    api
      .listBackups()
      .then((list) => current && setEntries(list))
      .catch((cause) => current && setError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [revision]);

  if (error) return <p className="panel__note is-error">{error}</p>;
  if (!entries) return null;
  if (entries.length === 0) {
    return (
      <p className="panel__note">
        Aucune modification enregistrée. Chaque écriture, déplacement ou suppression fait par
        l'agent apparaîtra ici.
      </p>
    );
  }
  return (
    <ol className="history">
      {entries.map((entry) => (
        <li key={entry.id} className="history__item">
          <span className="history__text">
            <span className="history__label">{told(entry.label)}</span>
            <span className="history__meta" title={entry.paths.join("\n")}>
              {moment.format(entry.created_at)}
              {entry.paths.length > 0 && `, ${filesOf(entry)}`}
            </span>
          </span>
          {entry.restored ? (
            <span className="history__state">Annulée</span>
          ) : entry.undoable ? (
            <button
              type="button"
              className="button button--small"
              onClick={() => onUndo(entry)}
              aria-label={`Annuler « ${told(entry.label)} »`}
            >
              Annuler
            </button>
          ) : (
            <span
              className="history__state"
              title="Trop de données ou fichier illisible : rien n'a pu être sauvegardé avant cette modification."
            >
              Non sauvegardée
            </span>
          )}
        </li>
      ))}
    </ol>
  );
}
