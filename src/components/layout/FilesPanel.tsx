import { Fragment, useEffect, useMemo, useRef, useState } from "react";
import {
  ChevronRight,
  Code,
  Download,
  ExternalLink,
  File,
  Folder,
  LocateFixed,
  Undo2,
  X,
} from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import { cn, formatBytes, plural } from "../../lib/format";
import { diffLines, highlightLines, languageOf, linesOf } from "../../lib/lines";
import { remarksMessage, rowOf, type Remark } from "../../lib/remarks";
import type { FilePreview, WorkspaceTreeEntry } from "../../lib/types";
import { useEvery } from "../../hooks/useEvery";
import { Markdown } from "../chat/Markdown";
import { MediaView } from "../chat/Media";
import { savePicture } from "../chat/PictureMenu";
import { PanelEdge } from "./PanelEdge";

interface Props {
  sessionId: string | null;
  workspace: string | null;
  /** File asked for from the conversation, a new object at each request. */
  opened: { path: string } | null;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  onUndo: () => void;
  /** Sends the remarks written on the lines to the agent. */
  onAnnotate: (text: string) => void;
}

/** Remarks not sent yet, by conversation: closing the panel does not lose them. */
const unsent = new Map<string, Remark[]>();

/** A path as the tree names it, whatever the way it was written. */
function keyOf(path: string, workspace: string | null) {
  const plain = (value: string) => value.replace(/\\/g, "/").toLowerCase();
  const root = workspace ? `${plain(workspace).replace(/\/$/, "")}/` : null;
  const key = plain(path).replace(/^\.\//, "");
  return root && key.startsWith(root) ? key.slice(root.length) : key;
}

/** The folder of the conversation, always there, and the file being read beside it. */
export function FilesPanel({
  sessionId,
  workspace,
  opened,
  onClose,
  onOpenPath,
  onUndo,
  onAnnotate,
}: Props) {
  const [shown, setShown] = useState<string | null>(null);
  /** Shows each file the agent changes; picking one by hand stops it. */
  const [following, setFollowing] = useState(true);
  const [changed, setChanged] = useState<string[]>([]);
  const last = useRef<number | null>(null);
  const [remarks, setRemarks] = useState<Remark[]>(() => unsent.get(sessionId ?? "") ?? []);
  const keep = (next: Remark[]) => {
    unsent.set(sessionId ?? "", next);
    setRemarks(next);
  };

  const show = (path: string) => {
    setFollowing(false);
    setShown(path);
  };
  useEffect(() => {
    if (opened) show(opened.path);
  }, [opened]);

  useEvery(
    async (current) => {
      if (!sessionId) return;
      const files = await api.changedFiles(sessionId).catch(() => null);
      if (!files || !current()) return;
      const paths = files.map((file) => file.path);
      setChanged((previous) => (previous.join("\n") === paths.join("\n") ? previous : paths));
      const at = files[0]?.at ?? 0;
      // What was changed before the panel opened is not news.
      if (following && last.current !== null && at > last.current) setShown(paths[0]);
      last.current = at;
    },
    2000,
    [sessionId, following],
  );

  const marks = useMemo(
    () => new Set(changed.map((path) => keyOf(path, workspace))),
    [changed, workspace],
  );
  const tree: Tree = {
    sessionId,
    shown: shown === null ? null : keyOf(shown, workspace),
    marks,
    keyOf: (path) => keyOf(path, workspace),
    onOpen: show,
  };

  return (
    <aside className={cn("panel is-files", shown !== null && "is-wide")} aria-label="Workspace">
      <PanelEdge kind={shown === null ? "narrow" : "wide"} />
      {shown !== null && (
        <FileView
          key={shown}
          path={shown}
          sessionId={sessionId}
          following={following}
          onClose={() => setShown(null)}
          onOpenPath={onOpenPath}
          remarks={remarks}
          onRemarks={keep}
          // The next change of the agent must not take the file away.
          onWriting={() => setFollowing(false)}
          onSend={() => {
            onAnnotate(remarksMessage(remarks));
            keep([]);
          }}
        />
      )}
      <section className="files__tree" aria-label="Arborescence">
        {shown !== null && <PanelEdge kind="tree" />}
        <header className="panel__head">
          <h2>Workspace</h2>
          <button
            type="button"
            className={cn("icon-button", following && "is-on")}
            onClick={() => {
              if (!following && changed[0]) setShown(changed[0]);
              setFollowing(!following);
            }}
            aria-pressed={following}
            title="Suivre l'agent : afficher chaque fichier qu'il modifie"
            aria-label="Suivre l'agent"
          >
            <LocateFixed size={15} aria-hidden />
          </button>
          <button
            type="button"
            className="icon-button"
            onClick={onUndo}
            title="Annuler la dernière modification de fichier"
            aria-label="Annuler la dernière modification de fichier"
          >
            <Undo2 size={15} aria-hidden />
          </button>
          <button
            type="button"
            className="icon-button"
            onClick={onClose}
            title="Fermer"
            aria-label="Fermer le panneau"
          >
            <X size={15} aria-hidden />
          </button>
        </header>
        <div className="panel__body">
          <FolderRows tree={tree} depth={0} />
        </div>
      </section>
    </aside>
  );
}

/** What every row of the tree needs. */
interface Tree {
  sessionId: string | null;
  /** Keys of the file being read, and of those the agent changed. */
  shown: string | null;
  marks: Set<string>;
  keyOf: (path: string) => string;
  onOpen: (path: string) => void;
}

/** Content of one folder, read when it opens and again while it stays open. */
function FolderRows({ tree, path, depth }: { tree: Tree; path?: string; depth: number }) {
  const [entries, setEntries] = useState<WorkspaceTreeEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEvery(
    async (current) => {
      try {
        const next = await api.workspaceTree(tree.sessionId, path);
        if (!current()) return;
        setEntries((previous) =>
          JSON.stringify(previous) === JSON.stringify(next) ? previous : next,
        );
        setError(null);
      } catch (cause) {
        if (current()) setError(errorMessage(cause));
      }
    },
    2000,
    [tree.sessionId, path],
  );

  if (error) return <p className="panel__note is-error">{error}</p>;
  if (!entries) return depth === 0 ? <p className="panel__note">Lecture du dossier</p> : null;
  if (entries.length === 0) {
    return (
      <p className="panel__note" style={depth ? { paddingLeft: 26 + depth * 14 } : undefined}>
        {depth
          ? "Dossier vide"
          : "Ce dossier est vide. Les fichiers créés par l'agent apparaîtront ici."}
      </p>
    );
  }
  return (
    <ul className="tree">
      {entries.map((entry) => (
        <TreeRow key={entry.path} entry={entry} depth={depth} tree={tree} />
      ))}
    </ul>
  );
}

function TreeRow({ entry, depth, tree }: { entry: WorkspaceTreeEntry; depth: number; tree: Tree }) {
  const key = tree.keyOf(entry.path);
  const holds = entry.is_dir && Boolean(tree.shown?.startsWith(`${key}/`));
  const [open, setOpen] = useState(holds);
  // The file being read is always in sight in the tree.
  useEffect(() => {
    if (holds) setOpen(true);
  }, [holds, tree.shown]);

  const selected = !entry.is_dir && tree.shown === key;
  const row = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (selected) row.current?.scrollIntoView?.({ block: "nearest" });
  }, [selected]);

  const changed = entry.is_dir
    ? !open && [...tree.marks].some((mark) => mark.startsWith(`${key}/`))
    : tree.marks.has(key);
  return (
    <li>
      <button
        ref={row}
        type="button"
        className={cn("tree__row", selected && "is-selected")}
        style={{ paddingLeft: 8 + depth * 14 }}
        onClick={() => (entry.is_dir ? setOpen((value) => !value) : tree.onOpen(entry.path))}
        aria-expanded={entry.is_dir ? open : undefined}
        aria-current={selected || undefined}
        title={entry.path}
      >
        <ChevronRight
          size={12}
          className={cn("tree__chevron", open && "is-open", !entry.is_dir && "is-hidden")}
          aria-hidden
        />
        {entry.is_dir ? <Folder size={14} aria-hidden /> : <File size={14} aria-hidden />}
        <span>{entry.name}</span>
        {changed && (
          <i className="tree__mark" role="img" aria-label="Modifié" title="Modifié par l'agent" />
        )}
      </button>
      {open && <FolderRows tree={tree} path={entry.path} depth={depth + 1} />}
    </li>
  );
}

const isText = (file: FilePreview) => file.kind === "text" || file.kind === "markdown";

/** One file: its code, its rendered Markdown, or the picture or sound itself. */
function FileView({
  path,
  sessionId,
  following,
  onClose,
  onOpenPath,
  remarks,
  onRemarks,
  onWriting,
  onSend,
}: {
  path: string;
  sessionId: string | null;
  /** Goes to what just changed. */
  following: boolean;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  /** Those of every file. */
  remarks: Remark[];
  onRemarks: (remarks: Remark[]) => void;
  onWriting: () => void;
  onSend: () => void;
}) {
  /** Remark being written, not kept yet. */
  const [draft, setDraft] = useState<Remark | null>(null);
  const [view, setView] = useState<{
    file: FilePreview;
    /** Its text before the conversation, null when there is nothing to compare. */
    before: string | null;
    /** Its text before the last change seen here. */
    previous: string | null;
    version: number;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Markdown as it is written: the only place where its changes show. */
  const [source, setSource] = useState(following);
  const stamp = useRef<string | null>(null);

  useEvery(
    async (current) => {
      try {
        const now = await api.fileStamp(path, sessionId);
        if (!current()) return;
        if (now === null) {
          stamp.current = null;
          return setError("Ce fichier n'existe plus.");
        }
        if (now === stamp.current) return;
        const [file, before] = await Promise.all([
          api.previewFile(path, sessionId),
          sessionId ? api.fileBefore(path, sessionId) : null,
        ]);
        if (!current()) return;
        stamp.current = now;
        setError(null);
        setView((shown) => ({
          file,
          before: file.truncated ? null : before,
          previous: shown && isText(shown.file) ? shown.file.content : null,
          version: (shown?.version ?? 0) + 1,
        }));
      } catch (cause) {
        if (current()) setError(errorMessage(cause));
      }
    },
    1000,
    [path, sessionId],
  );

  const code = useMemo(() => {
    if (!view || !isText(view.file)) return null;
    const after = linesOf(view.file.content);
    const before = view.before === null ? after : view.before === "" ? [] : linesOf(view.before);
    const rows = diffLines(before, after);
    const language = languageOf(path);
    const fresh = new Set(
      view.previous === null
        ? []
        : diffLines(linesOf(view.previous), after)
            .filter((row) => row.sign === "+")
            .map((row) => row.at),
    );
    return {
      rows,
      fresh,
      textOf: ({ sign, at }: { sign: string; at: number }) =>
        (sign === "-" ? before : after)[at] ?? "",
      after: highlightLines(after, language),
      before: rows.some((row) => row.sign === "-") ? highlightLines(before, language) : [],
      added: rows.filter((row) => row.sign === "+").length,
      removed: rows.filter((row) => row.sign === "-").length,
    };
  }, [view, path]);

  /** Remarks of this file by row; under -1, those whose line is gone. */
  const placed = useMemo(() => {
    const rows = new Map<number, Remark[]>();
    if (!code) return rows;
    for (const remark of draft ? [...remarks, draft] : remarks) {
      if (remark.path !== path) continue;
      const row = rowOf(remark, code.rows, code.textOf);
      rows.set(row, [...(rows.get(row) ?? []), remark]);
    }
    return rows;
  }, [code, remarks, draft, path]);
  const notes = (row: number) =>
    placed.get(row)?.map((remark) =>
      remark === draft ? (
        <RemarkForm
          key="draft"
          onCancel={() => setDraft(null)}
          onKeep={(text) => {
            onRemarks([...remarks, { ...remark, text }]);
            setDraft(null);
          }}
        />
      ) : (
        <div className="remark" key={remark.id}>
          <p>{remark.text}</p>
          <button
            type="button"
            className="icon-button"
            onClick={() => onRemarks(remarks.filter((other) => other !== remark))}
            title="Supprimer la remarque"
            aria-label="Supprimer la remarque"
          >
            <X size={13} aria-hidden />
          </button>
        </div>
      ),
    );

  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!following || !view) return;
    const target =
      body.current?.querySelector(".is-fresh") ??
      body.current?.querySelector(".is-added, .is-removed");
    target?.scrollIntoView?.({ block: "center" });
  }, [view, following]);

  const file = view?.file;
  const name = file?.name ?? path.split(/[\\/]/).pop() ?? path;
  const rendered = file?.kind === "markdown" && !source;
  return (
    <section className="files__view" aria-label="Fichier ouvert">
      <header className="panel__head">
        <h2 title={path}>{name}</h2>
        {code && code.added + code.removed > 0 && (
          <span className="files__count" title="Lignes changées depuis le début de la conversation">
            <b>+{code.added}</b> <i>−{code.removed}</i>
          </span>
        )}
        {file?.kind === "markdown" && (
          <button
            type="button"
            className={cn("icon-button", source && "is-on")}
            onClick={() => setSource((value) => !value)}
            aria-pressed={source}
            title="Afficher le texte source et ses modifications"
            aria-label="Afficher le texte source"
          >
            <Code size={15} aria-hidden />
          </button>
        )}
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
          onClick={() => onOpenPath(path)}
          title="Ouvrir avec son application"
          aria-label="Ouvrir avec son application"
        >
          <ExternalLink size={15} aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={onClose}
          title="Fermer le fichier"
          aria-label="Fermer le fichier"
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      <div className="panel__body preview" ref={body}>
        {error && <p className="panel__note is-error">{error}</p>}
        {!error && !file && <p className="panel__note">Lecture du fichier</p>}
        {file && (
          <MediaView file={file} className="preview__image" path={path} sessionId={sessionId} />
        )}
        {rendered && <Markdown onOpenPath={onOpenPath}>{file.content}</Markdown>}
        {code && !rendered && (
          <div className="code" tabIndex={0} role="group" aria-label={`Contenu de ${name}`}>
            {notes(-1)}
            {code.rows.map(({ sign, at }, index) => {
              const fresh = sign === "+" && code.fresh.has(at);
              return (
                <Fragment
                  // A line changed twice flashes twice.
                  key={`${sign}${at}${fresh ? ` ${view?.version}` : ""}`}
                >
                  <div
                    className={cn(
                      "code__row",
                      sign === "+" && "is-added",
                      sign === "-" && "is-removed",
                      fresh && "is-fresh",
                    )}
                  >
                    <button
                      type="button"
                      className="code__number"
                      data-number={sign === "-" ? "−" : at + 1}
                      onClick={() => {
                        onWriting();
                        const line = code.textOf({ sign, at });
                        setDraft({ id: Date.now(), path, sign, at, line, text: "" });
                      }}
                      // One stop per line would bury the rest: only the changed ones take the keyboard.
                      tabIndex={sign === " " ? -1 : 0}
                      title="Écrire une remarque sur cette ligne"
                      aria-label={
                        sign === "-"
                          ? "Écrire une remarque sur la ligne supprimée"
                          : `Écrire une remarque sur la ligne ${at + 1}`
                      }
                    />
                    <code
                      dangerouslySetInnerHTML={{
                        __html: (sign === "-" ? code.before : code.after)[at] || "\n",
                      }}
                    />
                  </div>
                  {notes(index)}
                </Fragment>
              );
            })}
          </div>
        )}
        {file?.kind === "other" && (
          <div className="panel__note">
            <p>Pas d'aperçu pour ce type de fichier ({formatBytes(file.size)}).</p>
            <button type="button" className="button button--small" onClick={() => onOpenPath(path)}>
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
      {remarks.length > 0 && (
        <footer className="remarks">
          <span>{plural(remarks.length, "remarque")}</span>
          <button type="button" className="button button--small" onClick={() => onRemarks([])}>
            Effacer
          </button>
          <button type="button" className="button button--small button--primary" onClick={onSend}>
            Envoyer à l'agent
          </button>
        </footer>
      )}
    </section>
  );
}

/** Where a remark is written, under its line. */
export function RemarkForm({
  onKeep,
  onCancel,
}: {
  onKeep: (text: string) => void;
  onCancel: () => void;
}) {
  const [text, setText] = useState("");
  const keep = () => text.trim() && onKeep(text.trim());
  return (
    <form
      className="remark is-draft"
      onSubmit={(event) => {
        event.preventDefault();
        keep();
      }}
    >
      <textarea
        autoFocus
        rows={2}
        value={text}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onCancel();
          } else if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
            event.preventDefault();
            keep();
          }
        }}
        placeholder="Ce qu'il faut corriger ici"
        aria-label="Remarque"
      />
      <div>
        <button type="button" className="button button--small" onClick={onCancel}>
          Annuler
        </button>
        <button type="submit" className="button button--small" disabled={!text.trim()}>
          Ajouter
        </button>
      </div>
    </form>
  );
}
