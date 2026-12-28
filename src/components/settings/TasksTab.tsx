import { useCallback, useEffect, useState } from "react";
import { Play, Trash2 } from "lucide-react";
import type { ScheduledTask, TaskRun } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { MAX_TASKS, describeRun, describeSchedule, newTask } from "../../lib/schedule";
import { Section, Segmented, Toggle, type TabProps } from "./fields";

const REPEATS: Array<{ id: ScheduledTask["repeat"]; label: string }> = [
  { id: "days", label: "À heure fixe" },
  { id: "hours", label: "À intervalle" },
  { id: "file", label: "Fichier déposé" },
  { id: "pull", label: "Pull request" },
  { id: "ci", label: "CI en échec" },
];
/** What a trigger does with the folder it is given. */
const TRIGGERS: Partial<Record<ScheduledTask["repeat"], string>> = {
  file: "Un lancement par arrivage, avec le chemin des nouveaux fichiers. Les sous-dossiers ne comptent pas, ni ce que la tâche écrit elle-même.",
  pull: "Le dossier d'un dépôt GitHub. Chaque pull request qui s'ouvre lance la tâche, avec son titre et sa branche. Demande gh, connecté à ton compte.",
  ci: "Le dossier d'un dépôt GitHub. Chaque exécution de GitHub Actions qui échoue lance la tâche, avec son nom et sa branche. Demande gh, connecté à ton compte.",
};
const DAYS = ["Lun", "Mar", "Mer", "Jeu", "Ven", "Sam", "Dim"];
// The names the modes have in Réglages, Dossiers et autorisations.
const APPROVALS: Array<{ id: NonNullable<ScheduledTask["approval"]>; label: string }> = [
  { id: "auto_safe", label: "Valider les modifications" },
  { id: "always_ask", label: "Tout valider" },
  { id: "auto_all", label: "Sans validation" },
];

/** What "Lancer maintenant" came to, until the run starts. */
interface Launch {
  text: string;
  failed: boolean;
}

/** Requests the agent starts by itself, at the times set here. */
export function TasksTab({ draft, update }: TabProps) {
  const tasks = draft.scheduled_tasks;
  const [runs, setRuns] = useState<Record<string, TaskRun>>({});
  const [launches, setLaunches] = useState<Record<string, Launch>>({});

  const refresh = useCallback(() => {
    // Without them the tab still edits the tasks: only "last start" is missing.
    api
      .getTaskRuns()
      .then(setRuns)
      .catch(() => undefined);
  }, []);
  useEffect(refresh, [refresh]);
  // Shown while a task runs: its end must show too.
  const running = Object.values(runs).some((run) => run.state === "running");
  useEffect(() => {
    if (!running) return;
    const timer = setInterval(refresh, 3000);
    return () => clearInterval(timer);
  }, [running, refresh]);

  const set = (next: ScheduledTask[]) => update((config) => ({ ...config, scheduled_tasks: next }));
  const patch = (id: string, change: Partial<ScheduledTask>) =>
    set(tasks.map((task) => (task.id === id ? { ...task, ...change } : task)));

  const launch = async (task: ScheduledTask) => {
    const say = (text: string, failed = false) =>
      setLaunches((previous) => ({ ...previous, [task.id]: { text, failed } }));
    say("Lancement");
    try {
      await api.runTaskNow(task);
      // From here on, the state of its run says more.
      setLaunches(({ [task.id]: _started, ...rest }) => rest);
      refresh();
    } catch (cause) {
      say(errorMessage(cause), true);
    }
  };

  return (
    <Section
      title="Lancements automatiques"
      description="Des demandes que l'agent lance seul, chacune dans une nouvelle conversation. À une heure, ou quand quelque chose arrive. Elles partent seulement quand Agion est ouvert : une tâche manquée est lancée une fois à la réouverture."
    >
      <p className="hint">
        Une tâche suit la validation des actions de tes réglages, sauf si tu lui en choisis une.
        Chaque lancement consomme du crédit comme une conversation.
      </p>
      {tasks.length > 0 && (
        <ul className="tasks">
          {tasks.map((task, index) => (
            <TaskEditor
              key={task.id}
              task={task}
              position={index + 1}
              run={runs[task.id]}
              launch={launches[task.id]}
              projects={draft.projects.map((project) => project.name)}
              onChange={(change) => patch(task.id, change)}
              onRemove={() => set(tasks.filter((item) => item.id !== task.id))}
              onLaunch={() => void launch(task)}
            />
          ))}
        </ul>
      )}
      <button
        type="button"
        className="button"
        disabled={tasks.length >= MAX_TASKS}
        onClick={() => set([...tasks, newTask()])}
      >
        Ajouter une tâche
      </button>
    </Section>
  );
}

function TaskEditor({
  task,
  position,
  run,
  launch,
  projects,
  onChange,
  onRemove,
  onLaunch,
}: {
  task: ScheduledTask;
  /** Its rank in the list, to tell the fields of one task from another's. */
  position: number;
  run: TaskRun | undefined;
  launch: Launch | undefined;
  /** Names of the projects a task can start in. */
  projects: string[];
  onChange: (change: Partial<ScheduledTask>) => void;
  onRemove: () => void;
  onLaunch: () => void;
}) {
  const last = launch ?? describeRun(run);
  const trigger = TRIGGERS[task.repeat];
  const [pickError, setPickError] = useState<string | null>(null);
  const pick = async () => {
    setPickError(null);
    try {
      const folder = await api.pickFolder();
      if (folder) onChange({ folder });
    } catch (cause) {
      setPickError(errorMessage(cause));
    }
  };
  const toggleDay = (day: number) => {
    const days = task.days.includes(day)
      ? task.days.filter((other) => other !== day)
      : [...task.days, day].sort();
    // A task with no day left would never start: the last one stays.
    if (days.length > 0) onChange({ days });
  };

  return (
    <li className="task">
      <div className="task__head">
        <input
          value={task.name}
          maxLength={60}
          placeholder="Nom de la tâche"
          aria-label={`Nom de la tâche ${position}`}
          onChange={(event) => onChange({ name: event.target.value })}
        />
        <Toggle
          checked={task.enabled}
          onChange={(enabled) => onChange({ enabled })}
          label="Active"
        />
        <button
          type="button"
          className="icon-button"
          title="Supprimer"
          aria-label={`Supprimer la tâche ${position}`}
          onClick={onRemove}
        >
          <Trash2 size={15} aria-hidden />
        </button>
      </div>
      <textarea
        rows={3}
        value={task.prompt}
        maxLength={8000}
        placeholder="Ce que l'agent doit faire à chaque lancement. Par exemple : « Résume les nouveaux fichiers du dossier Veille. »"
        aria-label={`Demande de la tâche ${position}`}
        onChange={(event) => onChange({ prompt: event.target.value })}
      />
      <div className="task__when">
        <Segmented
          label={`Répétition de la tâche ${position}`}
          value={task.repeat}
          options={REPEATS}
          onChange={(repeat) => onChange({ repeat })}
        />
        {trigger ? (
          <span className="task__folder">
            <input
              value={task.folder}
              placeholder="Dossier à surveiller"
              aria-label={`Dossier surveillé par la tâche ${position}`}
              onChange={(event) => onChange({ folder: event.target.value })}
            />
            <button type="button" className="button button--small" onClick={() => void pick()}>
              Choisir
            </button>
            {task.repeat === "file" && (
              <input
                className="task__pattern"
                value={task.pattern}
                maxLength={200}
                placeholder="*.pdf, *.jpg"
                aria-label={`Noms de fichier de la tâche ${position}`}
                title="Noms acceptés, séparés par des virgules. Vide : tous les fichiers."
                onChange={(event) => onChange({ pattern: event.target.value })}
              />
            )}
          </span>
        ) : task.repeat === "days" ? (
          <>
            <input
              type="time"
              value={task.time}
              aria-label={`Heure de la tâche ${position}`}
              // Cleared, the field gives "": the task keeps its time.
              onChange={(event) => event.target.value && onChange({ time: event.target.value })}
            />
            <div className="segmented" role="group" aria-label={`Jours de la tâche ${position}`}>
              {DAYS.map((label, index) => (
                <button
                  type="button"
                  key={label}
                  aria-pressed={task.days.includes(index + 1)}
                  className={cn(task.days.includes(index + 1) && "is-selected")}
                  onClick={() => toggleDay(index + 1)}
                >
                  {label}
                </button>
              ))}
            </div>
          </>
        ) : (
          <label className="task__every">
            Toutes les
            <input
              type="number"
              min={1}
              max={168}
              value={task.hours}
              aria-label={`Intervalle en heures de la tâche ${position}`}
              onChange={(event) => onChange({ hours: Math.max(1, Number(event.target.value)) })}
            />
            heures
          </label>
        )}
      </div>
      {trigger && (
        <p className="hint">
          {trigger} Ce qui est déjà là ne compte pas. Au plus 10 lancements par heure.
        </p>
      )}
      {pickError && (
        <p className="task__alone" role="alert">
          {pickError}
        </p>
      )}
      <div className="task__options">
        {projects.length > 0 && (
          <label>
            Projet
            <select
              value={task.project}
              aria-label={`Projet de la tâche ${position}`}
              title="La conversation démarre dans ce projet : son dossier et ses instructions s'appliquent"
              onChange={(event) => onChange({ project: event.target.value })}
            >
              <option value="">Aucun</option>
              {projects.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          </label>
        )}
        <label>
          Validation
          <select
            value={task.approval ?? ""}
            aria-label={`Validation de la tâche ${position}`}
            title="Ce que l'agent peut faire sans ton accord pendant ce lancement"
            onChange={(event) =>
              onChange({ approval: (event.target.value || null) as ScheduledTask["approval"] })
            }
          >
            <option value="">Comme mes réglages</option>
            {APPROVALS.map((mode) => (
              <option key={mode.id} value={mode.id}>
                {mode.label}
              </option>
            ))}
          </select>
        </label>
      </div>
      {task.approval === "auto_all" && (
        <p className="task__alone" role="note">
          Cette tâche agira seule : elle écrit, supprime et lance des commandes sans demander, même
          si tes réglages valident les modifications.
        </p>
      )}
      {task.approval === "always_ask" && (
        <p className="hint" role="note">
          Sans réponse au bout de cinq minutes, la tâche s'arrête et t'attend : elle n'avance que si
          tu es là.
        </p>
      )}
      <div className="task__foot">
        <span className="task__state">
          {describeSchedule(task)}
          <span className={cn("task__last", last.failed && "is-failed")} role="status">
            {last.text}
          </span>
        </span>
        <button
          type="button"
          className="button button--small"
          onClick={onLaunch}
          disabled={!task.prompt.trim()}
          title={
            task.prompt.trim()
              ? trigger
                ? "Lance la tâche tout de suite, une fois, sans rien de nouveau à lui montrer"
                : "Lance la tâche tout de suite, une fois"
              : "Écris d'abord la demande"
          }
        >
          <Play size={12} aria-hidden />
          Lancer maintenant
        </button>
      </div>
    </li>
  );
}
