import { useCallback, useEffect, useState } from "react";
import { Download, X } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import { Dialog } from "../ui/Dialog";
import { pictureFile, savePicture } from "./PictureMenu";

const SHOW = "agion-show-picture";

interface Shown {
  path: string;
  sessionId: string | null;
  name: string;
  /** Its content, when already read. */
  src?: string;
}

/** Shows a picture of the conversation in large, over the darkened window. */
export const showPicture = (picture: Shown) =>
  window.dispatchEvent(new CustomEvent<Shown>(SHOW, { detail: picture }));

/** The picture asked by `showPicture`. A click beside it closes it. */
export function Lightbox() {
  const [shown, setShown] = useState<Shown | null>(null);
  const [error, setError] = useState<string | null>(null);
  const close = useCallback(() => setShown(null), []);

  useEffect(() => {
    const onShow = (event: Event) => {
      setError(null);
      setShown((event as CustomEvent<Shown>).detail);
    };
    window.addEventListener(SHOW, onShow);
    return () => window.removeEventListener(SHOW, onShow);
  }, []);

  useEffect(() => {
    if (!shown || shown.src) return;
    let current = true;
    api.previewFile(shown.path, shown.sessionId).then(
      (file) => {
        if (!current) return;
        if (file.kind === "image") setShown({ ...shown, src: file.content });
        else setError("Image illisible.");
      },
      (cause) => current && setError(errorMessage(cause)),
    );
    return () => {
      current = false;
    };
  }, [shown]);

  if (!shown) return null;
  const { path, sessionId, name, src } = shown;
  return (
    <Dialog label={name || "Image"} onClose={close} className="lightbox">
      <div
        className="lightbox__stage"
        onClick={(event) => event.target === event.currentTarget && close()}
      >
        {src && <img src={src} alt={name} {...pictureFile(path, sessionId)} />}
        {error && <p role="alert">{error}</p>}
      </div>
      <div className="lightbox__actions">
        <button
          type="button"
          onClick={() => savePicture(path, sessionId)}
          title="Enregistrer l'image sous…"
          aria-label="Enregistrer l'image sous…"
        >
          <Download size={18} aria-hidden />
        </button>
        <button type="button" onClick={close} title="Fermer" aria-label="Fermer" data-autofocus>
          <X size={18} aria-hidden />
        </button>
      </div>
    </Dialog>
  );
}
