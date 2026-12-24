import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import type { FilePreview } from "../../lib/types";
import { api } from "../../lib/api";

/** Conversation whose folder the relative paths of an answer start from. */
export const MediaSession = createContext<string | null>(null);

/** A picture, a sound or a film, already read. */
export function MediaView({ file, className }: { file: FilePreview; className?: string }) {
  if (file.kind === "image") {
    return <img className={className} src={file.content} alt={file.name} />;
  }
  if (file.kind === "audio") return <audio controls src={file.content} aria-label={file.name} />;
  if (file.kind === "video") {
    return <video className={className} controls src={file.content} aria-label={file.name} />;
  }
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
  return <img className={className} src={src} alt="" />;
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
    return (
      <button type="button" className="media" onClick={open} title="Agrandir">
        <img src={file.content} alt={typeof label === "string" ? label : file.name} />
      </button>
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
