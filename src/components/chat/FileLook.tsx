import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { Download, ExternalLink, X } from "lucide-react";
import type { FilePreview } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { formatBytes } from "../../lib/format";
import { Dialog } from "../ui/Dialog";
import { Markdown } from "./Markdown";
import { MediaView } from "./Media";
import { savePicture } from "./PictureMenu";

/** A file joined to the message, in large, to check it is the right one before sending it. */
export function FileLook({
  path,
  name,
  sessionId,
  onOpen,
  onClose,
}: {
  path: string;
  name: string;
  sessionId: string | null;
  /** Opens it with its own application. */
  onOpen: () => void;
  onClose: () => void;
}) {
  const [file, setFile] = useState<FilePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    api
      .previewFile(path, sessionId)
      .then((preview) => current && setFile(preview))
      .catch((cause) => current && setError(errorMessage(cause)));
    return () => {
      current = false;
    };
  }, [path, sessionId]);

  // Out of the conversation, whose pane would hold it.
  return createPortal(
    <Dialog label={`Aperçu de ${name}`} onClose={onClose} className="look">
      <header className="panel__head">
        <h2 title={path}>{name}</h2>
        {file?.kind === "image" && (
          <button
            type="button"
            className="icon-button"
            onClick={() => savePicture(path, sessionId)}
            title="Enregistrer l'image sous…"
            aria-label="Enregistrer l'image sous…"
          >
            <Download size={15} aria-hidden />
          </button>
        )}
        <button
          type="button"
          className="icon-button"
          onClick={onOpen}
          title="Ouvrir avec son application"
          aria-label="Ouvrir avec son application"
        >
          <ExternalLink size={15} aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={onClose}
          title="Fermer l'aperçu"
          aria-label="Fermer l'aperçu"
          data-autofocus
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      <div className="look__body">
        {error && <p className="panel__note is-error">{error}</p>}
        {!error && !file && <p className="panel__note">Lecture du fichier</p>}
        {file && (
          <MediaView file={file} className="look__media" path={path} sessionId={sessionId} />
        )}
        {file?.kind === "markdown" && <Markdown>{file.content}</Markdown>}
        {file?.kind === "text" && <pre className="look__text">{file.content}</pre>}
        {file?.kind === "other" && (
          <div className="panel__note">
            <p>Pas d'aperçu pour ce fichier ({formatBytes(file.size)}).</p>
            <button type="button" className="button button--small" onClick={onOpen}>
              Ouvrir avec son application
            </button>
          </div>
        )}
        {file?.truncated && (
          <p className="panel__note">
            Le début seulement : ouvre le fichier pour le lire en entier.
          </p>
        )}
      </div>
    </Dialog>,
    document.body,
  );
}
