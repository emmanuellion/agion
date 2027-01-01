import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { Download } from "lucide-react";
import type { FilePreview } from "../../lib/types";
import { api } from "../../lib/api";
import { showPicture } from "./Lightbox";
import { pictureFile, savePicture } from "./PictureMenu";

/** Conversation whose folder the relative paths of an answer start from. */
export const MediaSession = createContext<string | null>(null);

/** A PDF, drawn by the reader of the webview. It wants an address, not a data URL. */
function PdfView({ file }: { file: FilePreview }) {
  const [src, setSrc] = useState<string>();
  useEffect(() => {
    const bytes = Uint8Array.from(atob(file.content.split(",")[1] ?? ""), (c) => c.charCodeAt(0));
    const url = URL.createObjectURL(new Blob([bytes], { type: "application/pdf" }));
    setSrc(url);
    return () => URL.revokeObjectURL(url);
  }, [file]);
  return <iframe className="pdf" src={src} title={file.name} />;
}

/** A picture, a sound, a film or a PDF, already read. */
export function MediaView({
  file,
  className,
  path,
  sessionId = null,
}: {
  file: FilePreview;
  className?: string;
  /** Where the file is, for the menu of a picture. */
  path?: string;
  sessionId?: string | null;
}) {
  if (file.kind === "image") {
    const origin = path ? pictureFile(path, sessionId) : {};
    return <img className={className} src={file.content} alt={file.name} {...origin} />;
  }
  if (file.kind === "audio") return <audio controls src={file.content} aria-label={file.name} />;
  if (file.kind === "video") {
    return <video className={className} controls src={file.content} aria-label={file.name} />;
  }
  if (file.kind === "pdf") return <PdfView file={file} />;
  return null;
}

/** A small picture of an image file, for a chip or a sent message. Shows
 * `fallback` while it loads, or when the file cannot be read. */
export function ImageThumb({
  path,
  sessionId,
  className,
  fallback,
}: {
  path: string;
  sessionId: string | null;
  className?: string;
  fallback?: ReactNode;
}) {
  const [src, setSrc] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    setSrc(null);
    api
      .previewFile(path, sessionId)
      .then((preview) => current && preview.kind === "image" && setSrc(preview.content))
      .catch(() => undefined);
    return () => {
      current = false;
    };
  }, [path, sessionId]);
  if (!src) return <>{fallback ?? null}</>;
  return <img className={className} src={src} alt="" {...pictureFile(path, sessionId)} />;
}

/** One of this computer, shown in the text of an answer. */
export function LocalMedia({
  path,
  label,
  onOpenPath,
}: {
  path: string;
  label: ReactNode;
  onOpenPath?: (path: string) => void;
}) {
  const sessionId = useContext(MediaSession);
  const [file, setFile] = useState<FilePreview | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    let current = true;
    setFailed(false);
    api
      .previewFile(path, sessionId)
      .then((preview) => current && setFile(preview))
      .catch(() => current && setFailed(true));
    return () => {
      current = false;
    };
  }, [path, sessionId]);

  const open = () => onOpenPath?.(path);
  if (file?.kind === "image") {
    const name = typeof label === "string" ? label : file.name;
    return (
      <span className="media media--picture">
        <button
          type="button"
          className="media__open"
          onClick={() => showPicture({ path, sessionId, name, src: file.content })}
          title="Agrandir"
        >
          <img src={file.content} alt={name} {...pictureFile(path, sessionId)} />
        </button>
        <button
          type="button"
          className="media__save"
          onClick={() => savePicture(path, sessionId)}
          title="Enregistrer l'image sous…"
          aria-label="Enregistrer l'image sous…"
        >
          <Download size={16} aria-hidden />
        </button>
      </span>
    );
  }
  if (file?.kind === "audio" || file?.kind === "video") {
    return (
      <span className="media">
        <MediaView file={file} />
      </span>
    );
  }
  return (
    <button type="button" className="link" onClick={open} title={path}>
      {label}
      {failed && " (fichier introuvable)"}
    </button>
  );
}
