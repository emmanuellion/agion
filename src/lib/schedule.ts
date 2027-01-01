import { told } from "./i18n";
import type { ScheduledTask, TaskRun } from "./types";

/** Most scheduled tasks the settings keep. */
export const MAX_TASKS = 20;

const DAYS = ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"];
export const enumeration = new Intl.ListFormat("fr-FR", { style: "long", type: "conjunction" });
const moment = new Intl.DateTimeFormat("fr-FR", {
  day: "numeric",
  month: "short",
  hour: "2-digit",
  minute: "2-digit",
});

/** A task ready to be written: every day at nine. Its id is what its last start is filed under. */
export function newTask(): ScheduledTask {
  return {
    id: crypto.randomUUID(),
    name: "",
    prompt: "",
    enabled: true,
    repeat: "days",
    time: "09:00",
    days: [1, 2, 3, 4, 5, 6, 7],
    hours: 24,
    folder: "",
    pattern: "",
    since: 0,
    project: "",
    approval: null,
    choice: null,
  };
}

/** « Dès que la CI échoue dans agion », « Chaque jour à 09:00 », « Les lundis et vendredis à 18:30 », « Toutes les 6 heures ». */
export function describeSchedule(task: ScheduledTask): string {
  const folder = task.folder.split(/[\\/]/).filter(Boolean).pop();
  const at = folder ? ` dans ${folder}` : " : choisis le dossier";
  if (task.repeat === "file") {
    return `Dès qu'un fichier ${task.pattern ? `${task.pattern} ` : ""}arrive${at}`;
  }
  if (task.repeat === "pull") return `Dès qu'une pull request s'ouvre${at}`;
  if (task.repeat === "ci") return `Dès que la CI échoue${at}`;
  if (task.repeat === "hours") {
    return task.hours <= 1 ? "Toutes les heures" : `Toutes les ${task.hours} heures`;
  }
  const days = [...new Set(task.days)].sort();
  const are = (...wanted: number[]) => days.join() === wanted.join();
  let when = `Les ${enumeration.format(days.map((day) => `${DAYS[day - 1]}s`))}`;
  if (days.length === 1) when = `Le ${DAYS[days[0] - 1]}`;
  else if (days.length === 0 || days.length === 7) when = "Chaque jour";
  else if (are(1, 2, 3, 4, 5)) when = "Du lundi au vendredi";
  else if (are(6, 7)) when = "Le week-end";
  return `${when} à ${task.time}`;
}

/** Where the last start of a task stands, in a few words. */
export function describeRun(run: TaskRun | undefined): { text: string; failed: boolean } {
  if (!run) return { text: "Jamais lancée", failed: false };
  const when = moment.format(run.at);
  switch (run.state) {
    case "running":
      return { text: `En cours depuis le ${when} : voir sa conversation`, failed: false };
    case "done":
      return { text: `Terminée, lancée le ${when}`, failed: false };
    case "blocked":
      return {
        text: `En attente de ton accord, lancée le ${when} : ${told(run.error ?? "")}. Ouvre sa conversation et relance.`,
        failed: true,
      };
    case "failed":
      return { text: `Échec, lancée le ${when} : ${told(run.error ?? "")}`, failed: true };
    default:
      return { text: `Dernier lancement le ${when}`, failed: false };
  }
}
