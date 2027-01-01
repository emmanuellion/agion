import { useEffect, useMemo, useState } from "react";
import type {
  ApiProbe,
  ApiProfile,
  Comparison,
  Config,
  ModelCandidate,
  SessionModel,
} from "../../lib/types";
import type { RunMark } from "../../hooks/useAgentRun";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { effortsOf, fitEffort } from "../../lib/efforts";
import { cn, formatDuration, plural } from "../../lib/format";
import {
  LOCAL,
  choiceLabel,
  modelGroups,
  sessionModel,
  withModel,
  type ModelChoice,
} from "../../lib/models";
import { readDiff } from "../../lib/pullDiff";
import { formatTokens, sessionCostFigure, sessionTokens } from "../../lib/usage";
import { Markdown } from "../chat/Markdown";
import { FileDiff } from "../layout/FileDiff";
import { ModelSelect } from "../settings/ModelSelect";
import { Toggle } from "../settings/fields";
import { Dialog } from "../ui/Dialog";

const MAX_MODELS = 4;

const nameOf = (choice: SessionModel | null) => (choice ? choiceLabel(choice) : "Model inconnu");

/** Names of the models compared, with their connection for those that have the same. */
function namesOf(entries: Comparison["entries"], profiles: ApiProfile[]): string[] {
  const names = entries.map((entry) => nameOf(entry.choice));
  return names.map((name, index) => {
    if (names.indexOf(name) === names.lastIndexOf(name)) return name;
    const origin = profiles.find((item) => item.id === entries[index].choice?.profile)?.name;
    return origin ? `${name}, ${origin}` : name;
  });
}

/** What to ask, to which models, and whether they may change the project. */
export function CompareForm({
  sessionId,
  initialPrompt,
  config,
  apiModels,
  localModels,
  onStarted,
  onClose,
}: {
  /** Conversation whose folder and project the models work in. */
  sessionId: string | null;
  initialPrompt: string;
  /** The settings with the model of that conversation. */
  config: Config;
  apiModels: Record<string, ApiProbe>;
  localModels: ModelCandidate[];
  onStarted: (id: string, errors: string[]) => void;
  onClose: () => void;
}) {
  const [prompt, setPrompt] = useState(initialPrompt);
  const [models, setModels] = useState<Array<SessionModel | null>>([sessionModel(config), null]);
  const [write, setWrite] = useState(false);
  /** Null while git is asked. */
  const [canWrite, setCanWrite] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    api.canCompareChanges(sessionId).then(
      (can) => current && setCanWrite(can),
      () => current && setCanWrite(false),
    );
    return () => {
      current = false;
    };
  }, [sessionId]);

  // Only the local model that is loaded: the server holds one at a time.
  const groups = useMemo(
    () =>
      modelGroups(config, apiModels, localModels)
        .map((group) =>
          group.id === LOCAL
            ? { ...group, models: group.models.filter((item) => item.model === config.model_path) }
            : group,
        )
        .filter((group) => group.models.length > 0),
    [config, apiModels, localModels],
  );
  const change = (index: number, choice: ModelChoice | undefined) => {
    const own = choice && withModel(config, choice);
    const next = own
      ? {
          ...sessionModel(own),
          effort: fitEffort(config.agent.reasoning_effort, effortsOf(own, apiModels)),
        }
      : null;
    setModels((all) => all.map((item, at) => (at === index ? next : item)));
  };
  const picked = models.filter((item) => item !== null);
  const twice = new Set(picked.map((item) => `${item.profile} ${item.model}`)).size < picked.length;

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      const { id, errors } = await api.startComparison(sessionId, prompt.trim(), picked, write);
      onStarted(id, errors.map(told));
    } catch (cause) {
      setError(errorMessage(cause));
      setBusy(false);
    }
  };

  return (
    <Dialog label="Comparer des models" onClose={onClose} className="project compare-form">
      <h2>Comparer des models</h2>
      <p className="project__lead">
        La même demande part vers chaque model, dans sa propre conversation. Tu vois ensuite leurs
        réponses côte à côte, avec leur durée et leur coût.
      </p>
      <label className="field">
        <span className="field__label">Demande</span>
        <textarea
          rows={5}
          value={prompt}
          autoFocus
          onChange={(event) => setPrompt(event.target.value)}
        />
      </label>
      <div className="field" role="group" aria-label="Models à comparer">
        <span className="field__label">Models</span>
        {models.map((value, index) => (
          <div className="field-row" key={index} aria-label={`Model ${index + 1}`} role="group">
            <ModelSelect
              value={value}
              groups={groups}
              empty="Choisir un model"
              onChange={(choice) => change(index, choice)}
            />
            {models.length > 2 && (
              <button
                type="button"
                className="button"
                onClick={() => setModels((all) => all.filter((_, at) => at !== index))}
              >
                Retirer
              </button>
            )}
          </div>
        ))}
        {models.length < MAX_MODELS && (
          <button
            type="button"
            className="link compare-form__add"
            onClick={() => setModels((all) => [...all, null])}
          >
            Ajouter un model
          </button>
        )}
        {twice && <span className="hint">Le même model est choisi deux fois.</span>}
      </div>
      <Toggle
        checked={write}
        onChange={setWrite}
        disabled={!canWrite}
        label="Laisser chaque model modifier sa copie du projet"
        description={
          canWrite === false
            ? "Il faut un dossier suivi par git, avec au moins un commit. Ici, les models lisent et répondent."
            : write
              ? "Chaque copie part du dernier commit, sans ce qui n'y est pas ni les dépendances installées. Tu choisis ensuite les changements à garder."
              : "Désactivé : les models lisent le projet et répondent, sans rien modifier."
        }
      />
      {error && (
        <div className="notice notice--error" role="alert">
          {error}
        </div>
      )}
      <div className="dialog__actions">
        <button type="button" className="button" onClick={onClose}>
          Annuler
        </button>
        <button
          type="button"
          className="button button--primary"
          onClick={() => void start()}
          disabled={busy || !prompt.trim() || picked.length < 2 || twice}
        >
          {busy ? "Lancement en cours" : "Lancer la comparaison"}
        </button>
      </div>
    </Dialog>
  );
}

/** What each model answered, changed, took and cost. */
export function ComparisonDialog({
  id,
  profiles,
  runs,
  onOpenSession,
  onOpenPath,
  onEnd,
  onClose,
}: {
  id: string;
  /** The connections, to tell two models of the same name. */
  profiles: ApiProfile[];
  runs: Record<string, RunMark>;
  onOpenSession: (id: string) => void;
  onOpenPath: (path: string, sessionId: string) => void;
  /** Keeps one conversation, or none, and deletes the others. */
  onEnd: (shown: Comparison, keep: string | null) => void;
  onClose: () => void;
}) {
  const [shown, setShown] = useState<Comparison | null>(null);
  const [error, setError] = useState<string | null>(null);
  const working = shown?.entries.some((entry) => entry.running) ?? true;
  const names = shown ? namesOf(shown.entries, profiles) : [];

  useEffect(() => {
    let current = true;
    const read = () =>
      api.getComparison(id).then(
        (next) => {
          if (!current) return;
          setShown(next);
          setError(null);
        },
        (cause) => current && setError(errorMessage(cause)),
      );
    void read();
    // While they work: their time and their cost move without an event.
    const timer = working ? window.setInterval(() => void read(), 2000) : undefined;
    return () => {
      current = false;
      window.clearInterval(timer);
    };
  }, [id, working]);

  return (
    <Dialog label="Comparaison de models" onClose={onClose} className="compare">
      <header className="compare__head">
        <h2>Comparaison</h2>
        {shown && <p>{shown.prompt}</p>}
      </header>
      {!shown && !error && <p className="compare__note">Lecture des réponses</p>}
      {error && (
        <div className="notice notice--error" role="alert">
          {error}
        </div>
      )}
      {shown && (
        <div className="compare__columns" style={{ "--columns": shown.entries.length } as object}>
          {shown.entries.map((entry, index) => (
            <Column
              key={entry.session_id}
              name={names[index]}
              entry={entry}
              copies={shown.copies}
              waiting={Boolean(runs[entry.session_id]?.approval)}
              working={working}
              onOpen={() => onOpenSession(entry.session_id)}
              onOpenPath={(path) => onOpenPath(path, entry.session_id)}
              onKeep={() => onEnd(shown, entry.session_id)}
              onError={setError}
            />
          ))}
        </div>
      )}
      <div className="dialog__actions">
        {shown && (
          <button
            type="button"
            className="button button--quiet-danger compare__delete"
            disabled={working}
            onClick={() => onEnd(shown, null)}
          >
            Supprimer la comparaison
          </button>
        )}
        <button type="button" className="button" onClick={onClose}>
          Fermer
        </button>
      </div>
    </Dialog>
  );
}

function Column({
  name,
  entry,
  copies,
  waiting,
  working,
  onOpen,
  onOpenPath,
  onKeep,
  onError,
}: {
  name: string;
  entry: Comparison["entries"][number];
  copies: boolean;
  waiting: boolean;
  /** One of the models still works: nothing can be kept yet. */
  working: boolean;
  onOpen: () => void;
  onOpenPath: (path: string) => void;
  onKeep: () => void;
  onError: (error: string) => void;
}) {
  const files = useMemo(() => readDiff(entry.diff ?? ""), [entry.diff]);
  const { input, cached, output } = sessionTokens(entry.cost, undefined);
  const tokens = input + cached + output;
  const cost = sessionCostFigure(entry.cost);
  const state = !entry.running
    ? entry.answer
      ? "Terminé"
      : "Arrêté sans réponse"
    : waiting
      ? "Attend ta réponse"
      : "Travaille";
  return (
    <section className="compare__column" aria-label={name}>
      <h3 title={name}>{name}</h3>
      <dl className="compare__facts">
        <dt>État</dt>
        <dd role="status">{state}</dd>
        <dt>Durée</dt>
        <dd>{formatDuration(entry.duration_ms)}</dd>
        <dt>Tokens</dt>
        <dd>{tokens > 0 ? formatTokens(tokens) : "Non comptés"}</dd>
        <dt>Coût</dt>
        <dd title={cost?.title}>{cost?.value ?? "Non compté"}</dd>
        {copies && (
          <>
            <dt>Changements</dt>
            <dd>
              {entry.running
                ? "Lus à la fin"
                : files.length === 0
                  ? "Aucun"
                  : `${plural(files.length, "fichier")}, +${files.reduce((sum, file) => sum + file.added, 0)} −${files.reduce((sum, file) => sum + file.removed, 0)}`}
            </dd>
          </>
        )}
      </dl>
      <div className="compare__actions">
        <button type="button" className="button button--small" onClick={onOpen}>
          Ouvrir la conversation
        </button>
        {entry.running ? (
          <button
            type="button"
            className="button button--small"
            onClick={() =>
              void api
                .cancelRun(entry.session_id)
                .catch((cause: unknown) => onError(errorMessage(cause)))
            }
          >
            Arrêter
          </button>
        ) : (
          <button
            type="button"
            className="button button--small button--primary"
            disabled={working}
            title={working ? "Possible quand tous les models ont fini" : undefined}
            onClick={onKeep}
          >
            {copies ? "Garder ces changements" : "Garder cette réponse"}
          </button>
        )}
      </div>
      <div className={cn("compare__answer", !entry.answer && "is-empty")}>
        {entry.answer ? (
          <Markdown onOpenPath={onOpenPath}>{entry.answer}</Markdown>
        ) : (
          <p>
            {entry.running
              ? "Sa réponse s'affiche ici à la fin."
              : "Ouvre sa conversation pour voir ce qui l'a arrêté."}
          </p>
        )}
      </div>
      {entry.error && <p className="form-error">{told(entry.error)}</p>}
      {files.map((file) => (
        <FileDiff key={file.path} file={file} closed />
      ))}
      {entry.cut && (
        <p className="compare__note">
          Les changements sont trop longs pour être montrés en entier. Ils seront tous gardés.
        </p>
      )}
    </section>
  );
}
