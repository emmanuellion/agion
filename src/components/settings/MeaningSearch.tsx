import { useCallback, useEffect, useState } from "react";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { formatBytes } from "../../lib/format";
import type { MeaningStatus } from "../../lib/types";
import { Section } from "./fields";

function describe(status: MeaningStatus): string {
  switch (status.state) {
    case "downloading":
      return `Téléchargement : ${formatBytes(status.done)} sur ${formatBytes(status.total)}.`;
    case "reading":
      return `Lecture des conversations : ${status.done} sur ${status.total}. Tu peux déjà chercher dans celles qui sont lues.`;
    case "ready":
      return "En service. Les conversations proches de ta recherche s'affichent sous les autres, dans la barre latérale.";
    default:
      return `Il faut télécharger un petit model de ${formatBytes(status.size)}, une seule fois.`;
  }
}

/** Search by meaning: its model is downloaded here, or removed. */
export function MeaningSearch() {
  const [status, setStatus] = useState<MeaningStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const busy = status?.state === "downloading" || status?.state === "reading";

  const look = useCallback(
    () =>
      api.meaningStatus().then(setStatus, (cause) => {
        setError(errorMessage(cause));
      }),
    [],
  );
  useEffect(() => {
    void look();
    if (!busy) return;
    const timer = window.setInterval(() => void look(), 500);
    return () => window.clearInterval(timer);
  }, [busy, look]);

  const act = async (action: () => Promise<void>, next: MeaningStatus["state"]) => {
    setError(null);
    try {
      await action();
      // Shown at once: the work starts in the background, a moment later.
      setStatus((now) => now && { ...now, state: next, done: 0, total: now.size, error: null });
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };
  const problem = error ?? (status?.error ? told(status.error) : null);

  return (
    <Section
      title="Recherche par le sens"
      description="Retrouve une conversation même si tu cherches avec d'autres mots : « papiers pour partir à l'étranger » trouve celle sur ton passeport. Tout est calculé sur cet ordinateur."
    >
      {status && (
        <div className="action">
          <p className="action__text" role="status">
            {describe(status)}
          </p>
          {status.state === "absent" && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.meaningInstall, "downloading")}
            >
              Télécharger le model
            </button>
          )}
          {status.state === "downloading" && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.meaningRemove, "absent")}
            >
              Annuler le téléchargement
            </button>
          )}
          {(status.state === "ready" || status.state === "reading") && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.meaningRemove, "absent")}
            >
              Supprimer le model
            </button>
          )}
        </div>
      )}
      {status?.state === "downloading" && (
        <progress
          className="meaning-progress"
          max={status.total}
          value={status.done}
          aria-label="Téléchargement du model de recherche"
        />
      )}
      {problem && (
        <p className="form-error" role="alert">
          {problem}
        </p>
      )}
    </Section>
  );
}
