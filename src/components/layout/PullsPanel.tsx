import { Fragment, useEffect, useMemo, useState, type ReactNode } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ArrowLeft, ChevronRight, ExternalLink, RefreshCw, X } from "lucide-react";
import { api, errorMessage } from "../../lib/api";
import { cn, plural } from "../../lib/format";
import { highlightLines, languageOf } from "../../lib/lines";
import { readDiff, type DiffFile } from "../../lib/pullDiff";
import type { Pull, PullDetail, PullList, PullNote, PullVerdict } from "../../lib/types";
import { Markdown } from "../chat/Markdown";
import { RemarkForm } from "./FilesPanel";

interface Props {
  sessionId: string | null;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  /** Sends the notes to the agent instead of publishing them. */
  onAnnotate: (text: string) => void;
}

const DECISIONS: Record<string, string> = {
  APPROVED: "Approuvée",
  CHANGES_REQUESTED: "Modifications demandées",
};

const VERDICTS: Array<{ id: PullVerdict; label: string }> = [
  { id: "COMMENT", label: "Commenter" },
  { id: "APPROVE", label: "Approuver" },
  { id: "REQUEST_CHANGES", label: "Demander des modifications" },
];

/** The pull requests of the project: read, reviewed, opened. */
export function PullsPanel({ sessionId, onClose, onOpenPath, onAnnotate }: Props) {
  const [list, setList] = useState<PullList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [asked, setAsked] = useState(0);
  const [shown, setShown] = useState<number | null>(null);
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    if (!sessionId) return;
    let current = true;
    setError(null);
    api.listPulls(sessionId).then(
      (next) => current && setList(next),
      (cause) => current && setError(errorMessage(cause)),
    );
    return () => {
      current = false;
    };
  }, [sessionId, asked]);

  const own = list?.pulls.find((pull) => pull.headRefName === list.branch);
  const canOpen = list && list.branch && list.branch !== list.base && !own;
  const back = () => {
    setShown(null);
    setCreating(false);
    setAsked((value) => value + 1);
  };

  if (sessionId && shown !== null) {
    return (
      <PullView
        key={shown}
        sessionId={sessionId}
        number={shown}
        onBack={back}
        onClose={onClose}
        onOpenPath={onOpenPath}
        onAnnotate={onAnnotate}
      />
    );
  }
  return (
    <aside className="panel" aria-label="Pull requests">
      <header className="panel__head">
        <h2>Pull requests</h2>
        <button
          type="button"
          className="icon-button"
          onClick={() => setAsked((value) => value + 1)}
          title="Actualiser"
          aria-label="Actualiser"
        >
          <RefreshCw size={15} aria-hidden />
        </button>
        <CloseButton onClose={onClose} />
      </header>
      <div className="panel__body">
        {error && <p className="panel__note is-error">{error}</p>}
        {!error && !list && <p className="panel__note">Lecture des pull requests</p>}
        {sessionId && list && canOpen && !creating && (
          <div className="panel__note">
            <p>
              Tu es sur <code>{list.branch}</code>, qui n'a pas de pull request.
            </p>
            <button
              type="button"
              className="button button--small"
              onClick={() => setCreating(true)}
            >
              Ouvrir une pull request
            </button>
          </div>
        )}
        {sessionId && list && creating && (
          <CreateForm sessionId={sessionId} list={list} onDone={back} />
        )}
        {list && list.pulls.length === 0 && !creating && (
          <p className="panel__note">Aucune pull request ouverte.</p>
        )}
        {list?.pulls.map((pull) => (
          <button
            key={pull.number}
            type="button"
            className="pull"
            onClick={() => setShown(pull.number)}
          >
            <span className="pull__title">{pull.title}</span>
            <span className="pull__meta">{metaOf(pull)}</span>
          </button>
        ))}
      </div>
    </aside>
  );
}

const metaOf = (pull: Pull) =>
  [
    `#${pull.number}`,
    pull.author?.login,
    pull.isDraft && "Brouillon",
    DECISIONS[pull.reviewDecision ?? ""],
  ]
    .filter(Boolean)
    .join(" · ");

function CloseButton({ onClose }: { onClose: () => void }) {
  return (
    <button
      type="button"
      className="icon-button"
      onClick={onClose}
      title="Fermer"
      aria-label="Fermer le panneau"
    >
      <X size={15} aria-hidden />
    </button>
  );
}

function CreateForm({
  sessionId,
  list,
  onDone,
}: {
  sessionId: string;
  list: PullList;
  onDone: () => void;
}) {
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [base, setBase] = useState(list.base);
  const [draft, setDraft] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const create = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.createPull(sessionId, title, body, base, draft);
      onDone();
    } catch (cause) {
      setError(errorMessage(cause));
      setBusy(false);
    }
  };
  return (
    <form
      className="pull-form"
      onSubmit={(event) => {
        event.preventDefault();
        void create();
      }}
    >
      <input
        autoFocus
        value={title}
        placeholder="Titre"
        aria-label="Titre de la pull request"
        onChange={(event) => setTitle(event.target.value)}
      />
      <textarea
        rows={5}
        value={body}
        placeholder="Ce qui change, et pourquoi"
        aria-label="Description de la pull request"
        onChange={(event) => setBody(event.target.value)}
      />
      <label>
        Vers la branche
        <input value={base} spellCheck={false} onChange={(event) => setBase(event.target.value)} />
      </label>
      <label className="pull-form__check">
        <input
          type="checkbox"
          checked={draft}
          onChange={(event) => setDraft(event.target.checked)}
        />
        Brouillon
      </label>
      <p className="hint">
        Les commits de {list.branch} sont envoyés sur GitHub. Ce qui n'est pas dans un commit reste
        ici.
      </p>
      {error && <p className="form-error">{error}</p>}
      <button
        type="submit"
        className="button button--small button--primary"
        disabled={busy || !title.trim()}
      >
        {busy ? "Envoi…" : "Envoyer et ouvrir"}
      </button>
    </form>
  );
}

/** « 3 réussies, 1 en échec » */
function checksOf(checks: PullDetail["statusCheckRollup"]): string | null {
  if (!checks?.length) return null;
  const states = checks.map((check) => check.conclusion || check.state || "");
  const passed = states.filter((state) => /^(SUCCESS|NEUTRAL|SKIPPED)$/.test(state)).length;
  const waiting = states.filter((state) => /^(|PENDING|EXPECTED)$/.test(state)).length;
  const failed = states.length - passed - waiting;
  return [
    passed && `${passed} ${passed > 1 ? "vérifications réussies" : "vérification réussie"}`,
    failed && `${failed} en échec`,
    waiting && `${waiting} en cours`,
  ]
    .filter(Boolean)
    .join(", ");
}

function PullView({
  sessionId,
  number,
  onBack,
  onClose,
  onOpenPath,
  onAnnotate,
}: {
  sessionId: string;
  number: number;
  onBack: () => void;
  onClose: () => void;
  onOpenPath: (path: string) => void;
  onAnnotate: (text: string) => void;
}) {
  const [pull, setPull] = useState<PullDetail | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState<PullNote[]>([]);
  const [verdict, setVerdict] = useState<PullVerdict>("COMMENT");
  const [body, setBody] = useState("");
  const [busy, setBusy] = useState(false);
  const [published, setPublished] = useState(0);

  useEffect(() => {
    let current = true;
    api.readPull(sessionId, number).then(
      (next) => current && setPull(next),
      (cause) => current && setError(errorMessage(cause)),
    );
    return () => {
      current = false;
    };
  }, [sessionId, number, published]);
  const files = useMemo(() => readDiff(pull?.diff ?? ""), [pull?.diff]);

  const publish = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.reviewPull(sessionId, number, verdict, body, notes);
      setNotes([]);
      setBody("");
      setPublished((value) => value + 1);
    } catch (cause) {
      setError(errorMessage(cause));
    }
    setBusy(false);
  };
  const tellAgent = () => {
    const lines = notes.map(
      (note) =>
        `- ${note.path}, ligne ${note.line}${note.old ? " (supprimée)" : ""} : ${note.text}`,
    );
    onAnnotate(
      [`Remarques sur la pull request #${number} (« ${pull?.title} ») :`, body.trim(), ...lines]
        .filter(Boolean)
        .join("\n"),
    );
    setNotes([]);
    setBody("");
  };
  const said = [...(pull?.comments ?? []), ...(pull?.reviews ?? [])].filter((item) =>
    item.body.trim(),
  );
  const checks = checksOf(pull?.statusCheckRollup ?? null);
  const empty = !body.trim() && notes.length === 0;

  return (
    <aside className="panel is-wide" aria-label={`Pull request ${number}`}>
      <header className="panel__head">
        <button
          type="button"
          className="icon-button"
          onClick={onBack}
          title="Toutes les pull requests"
          aria-label="Toutes les pull requests"
        >
          <ArrowLeft size={15} aria-hidden />
        </button>
        <h2 title={pull?.title}>{pull?.title ?? `#${number}`}</h2>
        {pull && (
          <button
            type="button"
            className="icon-button"
            onClick={() => void openUrl(pull.url)}
            title="Ouvrir sur GitHub"
            aria-label="Ouvrir sur GitHub"
          >
            <ExternalLink size={15} aria-hidden />
          </button>
        )}
        <CloseButton onClose={onClose} />
      </header>
      <div className="panel__body pull-view">
        {!error && !pull && <p className="panel__note">Lecture de la pull request</p>}
        {error && !pull && <p className="panel__note is-error">{error}</p>}
        {pull && (
          <>
            <p className="pull__meta">
              {metaOf(pull)} · {pull.headRefName} vers {pull.baseRefName}
              {checks && ` · ${checks}`}
            </p>
            {pull.body.trim() && <Markdown onOpenPath={onOpenPath}>{pull.body}</Markdown>}
            {said.map((item, index) => (
              <div className="pull-said" key={index}>
                <strong>{item.author?.login ?? "Compte supprimé"}</strong>
                <Markdown onOpenPath={onOpenPath}>{item.body}</Markdown>
              </div>
            ))}
            {files.map((file) => (
              <FileDiff
                key={file.path}
                file={file}
                notes={notes.filter((note) => note.path === file.path)}
                onAdd={(note) => setNotes([...notes, note])}
                onRemove={(note) => setNotes(notes.filter((other) => other !== note))}
              />
            ))}
            {pull.cut && (
              <p className="panel__note">
                Les modifications sont trop longues pour être montrées en entier : la suite est sur
                GitHub.
              </p>
            )}
          </>
        )}
      </div>
      {pull && (
        <footer className="pull-review">
          <textarea
            rows={2}
            value={body}
            placeholder="Ton avis. Clique sur un numéro de ligne pour y laisser une note."
            aria-label="Avis sur la pull request"
            onChange={(event) => setBody(event.target.value)}
          />
          {error && <p className="form-error">{error}</p>}
          <div>
            <span>{notes.length > 0 && plural(notes.length, "note")}</span>
            <button
              type="button"
              className="button button--small"
              onClick={tellAgent}
              disabled={empty}
            >
              Envoyer à l'agent
            </button>
            <select
              value={verdict}
              aria-label="Type d'avis"
              onChange={(event) => setVerdict(event.target.value as PullVerdict)}
            >
              {VERDICTS.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.label}
                </option>
              ))}
            </select>
            <button
              type="button"
              className="button button--small button--primary"
              onClick={() => void publish()}
              disabled={busy || (empty && verdict !== "APPROVE")}
            >
              Publier sur GitHub
            </button>
          </div>
        </footer>
      )}
    </aside>
  );
}

/** Files longer than this start closed: they would bury the others. */
const LONG = 400;

function FileDiff({
  file,
  notes,
  onAdd,
  onRemove,
}: {
  file: DiffFile;
  notes: PullNote[];
  onAdd: (note: PullNote) => void;
  onRemove: (note: PullNote) => void;
}) {
  const [open, setOpen] = useState(file.lines.length <= LONG);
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
          <button
            type="button"
            className="code__number"
            data-number={line}
            onClick={() => setDraft(index)}
            tabIndex={sign === " " ? -1 : 0}
            title="Écrire une note sur cette ligne"
            aria-label={`Écrire une note sur la ligne ${line}${old ? " supprimée" : ""}`}
          />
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
                onClick={() => onRemove(note)}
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
              onAdd({ path: file.path, line, old, text });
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
