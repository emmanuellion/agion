import { useEffect, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink, RotateCw, X } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import { REMOTE } from "../../lib/host";
import { PanelEdge } from "./PanelEdge";

interface Props {
  /** Pages of the conversation: files of its folder, or addresses of a running site. */
  pages: string[];
  page: string | undefined;
  onPage: (page: string) => void;
  sessionId: string | null;
  /** Changes when the agent touched files: the page is shown again. */
  changes: string;
  running: boolean;
  onClose: () => void;
}

/** What the tunnel to the server lacks to show this address. */
export const forwarded = (url: string) => {
  const port = new URL(url).port || "80";
  return `-L ${port}:127.0.0.1:${port}`;
};

/** The page the agent works on, beside the conversation, kept up to date. */
export function LivePanel({ pages, page, onPage, sessionId, changes, running, onClose }: Props) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [url, setUrl] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    let current = true;
    setUrl(null);
    setError(null);
    if (!page) return;
    api
      .livePage(page, sessionId)
      .then((address) => current && setUrl(address))
      .catch((cause) => current && setError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [page, sessionId, attempt]);

  // Asked to the page itself, which keeps its place. A development server does it alone.
  useEffect(() => {
    frame.current?.contentWindow?.postMessage("agion-reload", "*");
  }, [changes]);

  // A site stops with the agent's work: say so, rather than leave a blank page.
  useEffect(() => {
    if (!page?.startsWith("http")) return;
    let current = true;
    api
      .livePage(page, sessionId)
      .then((address) => {
        if (!current) return;
        setUrl(address);
        setError(null);
      })
      .catch((cause) => current && setError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [page, sessionId, changes, running]);

  return (
    <aside className="panel is-page" aria-label="Aperçu en direct">
      <PanelEdge kind="wide" />
      <header className="panel__head">
        {pages.length > 1 ? (
          <select
            className="live__pages"
            aria-label="Page affichée"
            value={page}
            onChange={(event) => onPage(event.target.value)}
          >
            {pages.map((item) => (
              <option key={item}>{item}</option>
            ))}
          </select>
        ) : (
          <h2 title={page}>{page ?? "Aperçu en direct"}</h2>
        )}
        <button
          type="button"
          className="icon-button"
          disabled={!page}
          onClick={() => setAttempt((value) => value + 1)}
          title="Recharger la page"
          aria-label="Recharger la page"
        >
          <RotateCw size={15} aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button"
          disabled={!url}
          onClick={() => url && void openUrl(url)}
          title="Ouvrir dans le navigateur"
          aria-label="Ouvrir dans le navigateur"
        >
          <ExternalLink size={15} aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={onClose}
          title="Fermer"
          aria-label="Fermer l'aperçu"
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      {REMOTE && url && (
        <p className="panel__note is-tunnel">
          Cette page vient du serveur. Si elle reste vide, relance ton tunnel SSH en y ajoutant{" "}
          <code>{forwarded(url)}</code>
        </p>
      )}
      {error ? (
        <p className="panel__note is-error" role="alert">
          {error}
        </p>
      ) : !page ? (
        <p className="panel__note">
          {running
            ? "La page apparaîtra ici dès que l'agent l'aura créée."
            : "Aucune page dans cette conversation. Demande à l'agent d'en créer une : elle s'affichera ici pendant qu'il travaille."}
        </p>
      ) : url ? (
        // Another origin than Agion, without the right to leave the frame.
        <iframe
          key={`${url} ${attempt}`}
          ref={frame}
          className="live__frame"
          title={`Aperçu de ${page}`}
          src={url}
          sandbox="allow-scripts allow-same-origin allow-forms"
        />
      ) : (
        <p className="panel__note">Ouverture de la page</p>
      )}
    </aside>
  );
}
