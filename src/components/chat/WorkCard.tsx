import { useContext, useEffect, useState } from "react";
import { AppWindow, Check, FileText, Undo2 } from "lucide-react";
import { showPicture } from "./Lightbox";
import { pictureFile } from "./PictureMenu";
import { MediaSession } from "./Media";
import { api } from "../../lib/api";
import { cn, plural } from "../../lib/format";
import { told } from "../../lib/i18n";
import { isImage, isPage, undoOf, type Undo, type Work, type WorkFile } from "../../lib/work";

const CHANGES: Record<WorkFile["change"], [one: string, many: string]> = {
  created: ["créé", "créés"],
  changed: ["modifié", "modifiés"],
  deleted: ["supprimé", "supprimés"],
};
/** Past this, the files wait behind a button. */
const SHOWN_FILES = 4;

/** « 2 fichiers créés, 1 modifié ». */
function countOf(files: WorkFile[]): string {
  return Object.entries(CHANGES)
    .map(
      ([change, words]) => [files.filter((file) => file.change === change).length, words] as const,
    )
    .filter(([count]) => count > 0)
    .map(([count, [one, many]], index) =>
      index === 0
        ? `${plural(count, "fichier")} ${count > 1 ? many : one}`
        : `${count} ${count > 1 ? many : one}`,
    )
    .join(", ");
}

interface Props {
  work: Work;
  sessionId: string | null;
  /** Times of the request and of the one that follows. */
  from: number;
  to: number;
  /** The work just ended under the user's eyes. */
  fresh: boolean;
  /** Changes when files may have changed: what can be undone is read again. */
  revision: number;
  onOpenPath: (path: string) => void;
  /** Shows a page beside the conversation. */
  onShowPage: (page: string) => void;
  onUndo: (undo: Undo) => void;
}

/** What a request gave: its pictures, its files, and the way back. */
export function WorkCard({
  work,
  sessionId,
  from,
  to,
  fresh,
  revision,
  onOpenPath,
  onShowPage,
  onUndo,
}: Props) {
  const [all, setAll] = useState(false);
  const [undo, setUndo] = useState<Undo | null>(null);
  const { files, pictures, steps } = work;

  useEffect(() => {
    if (!sessionId) return;
    let current = true;
    api
      .listBackups()
      .then((entries) => current && setUndo(undoOf(entries, sessionId, from, to)))
      // Without the history the card only loses its button.
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [sessionId, from, to, revision]);

  const shown = all ? files : files.slice(0, SHOWN_FILES);
  const images = files.filter((file) => file.change !== "deleted" && isImage(file.path));
  const page = files.filter((file) => file.change !== "deleted" && isPage(file.path)).pop();

  return (
    <section className={cn("work", fresh && "is-fresh")} aria-label="Résultat du travail">
      <header className="work__head">
        <Check size={15} className="work__tick" aria-hidden />
        <h3>{files.length > 0 ? countOf(files) : "Résultat"}</h3>
        {steps && (
          <span className="work__steps">
            {plural(steps.done, "étape")} sur {steps.total}
          </span>
        )}
      </header>

      {pictures.length + images.length > 0 && (
        <div className="work__pictures">
          {pictures.map((picture) => (
            <Thumb
              key={picture.path}
              label={picture.label ? told(picture.label) : "Aperçu"}
              load={() => api.readPreview(picture.path)}
              path={picture.path}
              opens
            />
          ))}
          {images.slice(0, 4).map(({ path }) => (
            <Thumb
              key={`${path} ${revision}`}
              label={path}
              load={() =>
                api
                  .previewFile(path, sessionId)
                  .then((file) => (file.kind === "image" ? file.content : null))
              }
              path={path}
              opens
            />
          ))}
        </div>
      )}

      {files.length > 0 && (
        <ul className="work__files">
          {shown.map(({ path, change }) => {
            const name = path.split("/").pop() ?? path;
            const folder = path.slice(0, -name.length).replace(/\/$/, "");
            const text = (
              <>
                <FileText size={14} aria-hidden />
                <span className="work__name">{name}</span>
                {folder && <span className="work__folder">{folder}</span>}
                <span className="work__change">{CHANGES[change][0]}</span>
              </>
            );
            return (
              <li key={path}>
                {change === "deleted" ? (
                  <span className="work__file" title={path}>
                    {text}
                  </span>
                ) : (
                  <button
                    type="button"
                    className="work__file"
                    title={`Ouvrir ${path}`}
                    onClick={() => onOpenPath(path)}
                  >
                    {text}
                  </button>
                )}
              </li>
            );
          })}
        </ul>
      )}

      <footer className="work__actions">
        {page && (
          <button
            type="button"
            className="button button--small"
            onClick={() => onShowPage(page.path)}
          >
            <AppWindow size={13} aria-hidden />
            Voir la page
          </button>
        )}
        {files.length > SHOWN_FILES && (
          <button type="button" className="ghost" onClick={() => setAll(!all)} aria-expanded={all}>
            {all ? "Réduire la liste" : `Voir les ${files.length} fichiers`}
          </button>
        )}
        {undo && undo.entries.length > 0 && (
          <button type="button" className="ghost" onClick={() => onUndo(undo)}>
            <Undo2 size={13} aria-hidden />
            Annuler ces modifications
          </button>
        )}
        {undo?.done && <span className="work__undone">Modifications annulées</span>}
      </footer>
    </section>
  );
}

/** A picture read from the disk, or nothing when it is gone: old previews are cleaned. */
export function Thumb({
  label,
  path,
  load,
  opens = false,
}: {
  label: string;
  path: string;
  load: () => Promise<string | null>;
  /** Shown in large on a click. Not inside something that is clicked as a whole. */
  opens?: boolean;
}) {
  const sessionId = useContext(MediaSession);
  const [image, setImage] = useState<string | null | undefined>();
  useEffect(() => {
    let current = true;
    load()
      .catch(() => null)
      .then((data) => current && setImage(data));
    return () => {
      current = false;
    };
    // The path is the identity of the picture.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  if (image === null) return null;
  const picture = image ? (
    <img src={image} alt={opens ? label : ""} {...pictureFile(path, sessionId)} />
  ) : null;
  if (!opens || !image) return <span className="thumb">{picture}</span>;
  return (
    <button
      type="button"
      className="thumb"
      title={`Ouvrir ${label}`}
      onClick={() => showPicture({ path, sessionId, name: label, src: image })}
    >
      {picture}
    </button>
  );
}
