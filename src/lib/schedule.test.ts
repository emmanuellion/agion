import { expect, test } from "vitest";
import type { ScheduledTask, TaskRun } from "./types";
import { describeRun, describeSchedule, newTask } from "./schedule";

const task = (patch: Partial<ScheduledTask>): ScheduledTask => ({ ...newTask(), ...patch });

test("a schedule reads the way one would say it", () => {
  expect(describeSchedule(task({}))).toBe("Chaque jour à 09:00");
  expect(describeSchedule(task({ days: [5, 1, 3], time: "18:30" }))).toBe(
    "Les lundis, mercredis et vendredis à 18:30",
  );
  expect(describeSchedule(task({ days: [2] }))).toBe("Le mardi à 09:00");
  expect(describeSchedule(task({ days: [1, 2, 3, 4, 5] }))).toBe("Du lundi au vendredi à 09:00");
  expect(describeSchedule(task({ days: [7, 6] }))).toBe("Le week-end à 09:00");
  // The time and the days no longer count once it repeats by the hour.
  expect(describeSchedule(task({ repeat: "hours", hours: 6, days: [2] }))).toBe(
    "Toutes les 6 heures",
  );
  expect(describeSchedule(task({ repeat: "hours", hours: 1 }))).toBe("Toutes les heures");
});

test("a new task has its own id and runs every day", () => {
  const [first, second] = [newTask(), newTask()];
  expect(first.id).not.toBe(second.id);
  expect(first).toMatchObject({ enabled: true, repeat: "days", days: [1, 2, 3, 4, 5, 6, 7] });
});

test("the last start says when, and where it stands", () => {
  const at = new Date(2026, 11, 7, 9, 5).getTime();
  expect(describeRun(undefined)).toEqual({ text: "Jamais lancée", failed: false });
  const run = (state: TaskRun["state"], error: string | null = null) =>
    describeRun({ at, session_id: "s", state, error });
  expect(run("unknown")).toEqual({ text: "Dernier lancement le 7 déc., 09:05", failed: false });
  expect(run("running").text).toBe("En cours depuis le 7 déc., 09:05 : voir sa conversation");
  expect(run("done")).toEqual({ text: "Terminée, lancée le 7 déc., 09:05", failed: false });
  expect(run("failed", "pas de clé")).toEqual({
    text: "Échec, lancée le 7 déc., 09:05 : pas de clé",
    failed: true,
  });
  expect(run("blocked", "Écrire a.md")).toEqual({
    text: "En attente de ton accord, lancée le 7 déc., 09:05 : Écrire a.md. Ouvre sa conversation et relance.",
    failed: true,
  });
});
