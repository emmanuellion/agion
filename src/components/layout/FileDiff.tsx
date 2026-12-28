import { Fragment, useMemo, useState, type ReactNode } from "react";
import { ChevronRight, X } from "lucide-react";
import { cn } from "../../lib/format";
import { highlightLines, languageOf } from "../../lib/lines";
import type { DiffFile } from "../../lib/pullDiff";
import type { PullNote } from "../../lib/types";
import { RemarkForm } from "./FilesPanel";

/** Files longer than this start closed: they would bury the others. */
const LONG = 400;

/** One file of a diff. With `onAdd`, its lines take notes. */
export function FileDiff({
  file,
  notes = [],
  closed = false,
  onAdd,
  onRemove,
}: {
  file: DiffFile;
  notes?: PullNote[];
  /** Starts closed, whatever its length. */
  closed?: boolean;
  onAdd?: (note: PullNote) => void;
  onRemove?: (note: PullNote) => void;
}) {
  const [open, setOpen] = useState(!closed && file.lines.length <= LONG);
  /** Index of the line being written on. */
  const [draft, setDraft] = useState<number | null>(null);
  const html = useMemo(
    () =>
      open
        ? highlightLines(
            file.lines.map((line) => line.text),
            languageOf(file.path),
          )
        : [],
    [file, open],
  );
  const row = (index: number): ReactNode => {
    const { sign, line, text } = file.lines[index];
    if (sign === "@") return <div className="pull-hunk">{text || "…"}</div>;
    const old = sign === "-";
    return (
      <>
        <div className={cn("code__row", sign === "+" && "is-added", old && "is-removed")}>
          {onAdd ? (
            <button
              type="button"
              className="code__number"
              data-number={line}
              onClick={() => setDraft(index)}
              tabIndex={sign === " " ? -1 : 0}
              title="Écrire une note sur cette ligne"
              aria-label={`Écrire une note sur la ligne ${line}${old ? " supprimée" : ""}`}
            />
          ) : (
            <span className="code__number" data-number={line} aria-hidden />
          )}
          <code dangerouslySetInnerHTML={{ __html: html[index] || "\n" }} />
        </div>
        {notes
          .filter((note) => note.line === line && note.old === old)
          .map((note, at) => (
            <div className="remark" key={at}>
              <p>{note.text}</p>
              <button
                type="button"
                className="icon-button"
                onClick={() => onRemove?.(note)}
                title="Supprimer la note"
                aria-label="Supprimer la note"
              >
                <X size={13} aria-hidden />
              </button>
            </div>
          ))}
        {draft === index && (
          <RemarkForm
            onCancel={() => setDraft(null)}
            onKeep={(text) => {
              onAdd?.({ path: file.path, line, old, text });
              setDraft(null);
            }}
          />
        )}
      </>
    );
  };
  return (
    <details
      className="pull-file"
      open={open}
      onToggle={(event) => setOpen(event.currentTarget.open)}
    >
      <summary>
        <ChevronRight size={14} aria-hidden />
        <span>{file.path}</span>
        <span className="files__count">
          <b>+{file.added}</b> <i>−{file.removed}</i>
        </span>
      </summary>
      {open && (
        <div className="code" role="group" aria-label={`Modifications de ${file.path}`}>
          {file.lines.length === 0 && (
            <p className="panel__note">Rien à montrer : renommé, vide ou binaire.</p>
          )}
          {file.lines.map((_, index) => (
            <Fragment key={index}>{row(index)}</Fragment>
          ))}
        </div>
      )}
    </details>
  );
}
