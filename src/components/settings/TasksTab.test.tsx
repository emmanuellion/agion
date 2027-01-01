// @vitest-environment jsdom
import { useState } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Config, ScheduledTask } from "../../lib/types";
import { api } from "../../lib/api";
import { newTask } from "../../lib/schedule";
import { TasksTab } from "./TasksTab";

vi.mock("../../lib/api", () => ({
  api: { getTaskRuns: vi.fn(), runTaskNow: vi.fn(), pickFolder: vi.fn() },
  errorMessage: String,
}));

const openSettings = vi.fn();

/** Opens a menu of the task by its title, and picks in it. */
const choose = (menu: string, item: RegExp) => {
  fireEvent.click(screen.getByTitle(menu));
  fireEvent.click(screen.getByRole("menuitemradio", { name: item }));
};

/** The tasks as the tab last left them. */
let tasks: ScheduledTask[] = [];

function Harness({ initial, projects = [] }: { initial: ScheduledTask[]; projects?: string[] }) {
  const [draft, setDraft] = useState({
    scheduled_tasks: initial,
    agent: { reasoning_effort: "high", approval_mode: "auto_safe" },
    model_path: null,
    model: {
      provider: "api",
      active_profile: "grand",
      profiles: [
        { id: "grand", name: "Grand", model: "grand-1", base_url: "https://a.example" },
        { id: "petit", name: "Petit", model: "petit-1", base_url: "https://b.example" },
      ],
    },
    projects: projects.map((name) => ({ name, instructions: "", workspace: "" })),
  } as unknown as Config);
  tasks = draft.scheduled_tasks;
  return (
    <TasksTab
      draft={draft}
      update={setDraft}
      expert={false}
      apiModels={{}}
      onOpenSettings={openSettings}
    />
  );
}

const VEILLE: ScheduledTask = { ...newTask(), id: "veille", name: "Veille", prompt: "Résume." };

// With braces: a value returned here would be called as a teardown, and the mock is a function.
beforeEach(() => {
  vi.mocked(api.getTaskRuns).mockResolvedValue({});
});
afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test("a task is added, written, and given its days", () => {
  render(<Harness initial={[]} />);
  fireEvent.click(screen.getByRole("button", { name: "Ajouter une tâche" }));
  fireEvent.change(screen.getByLabelText("Nom de la tâche 1"), { target: { value: "Veille" } });
  fireEvent.change(screen.getByLabelText("Demande de la tâche 1"), {
    target: { value: "Résume les nouveaux fichiers." },
  });
  fireEvent.change(screen.getByLabelText("Heure de la tâche 1"), { target: { value: "07:30" } });
  for (const day of ["Sam", "Dim"]) fireEvent.click(screen.getByRole("button", { name: day }));

  expect(tasks).toHaveLength(1);
  expect(tasks[0]).toMatchObject({
    name: "Veille",
    prompt: "Résume les nouveaux fichiers.",
    enabled: true,
    repeat: "days",
    time: "07:30",
    days: [1, 2, 3, 4, 5],
  });
  expect(screen.getByText(/Du lundi au vendredi à 07:30/)).toBeTruthy();
  expect(screen.getByRole("button", { name: "Sam" }).getAttribute("aria-pressed")).toBe("false");
});

test("a task picks its model and its effort in the menus of the chat", () => {
  render(<Harness initial={[VEILLE]} />);
  const model = screen.getByTitle("Model");
  expect(model.textContent).toBe("grand-1comme mes réglages");
  expect(screen.getByTitle("Effort").textContent).toBe("High");

  choose("Model", /petit-1/);
  expect(tasks[0].choice).toMatchObject({ profile: "petit", model: "petit-1", effort: "high" });
  expect(model.textContent).toBe("petit-1");
  choose("Effort", /Low/);
  expect(tasks[0].choice).toMatchObject({ model: "petit-1", effort: "low" });

  choose("Model", /Comme mes réglages/);
  expect(tasks[0].choice).toBeNull();
  // Only one entry is the one in use: the settings, not the model they name.
  fireEvent.click(model);
  expect(screen.getAllByRole("menuitemradio", { checked: true })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: /Connecter une API/ }));
  expect(openSettings).toHaveBeenCalledWith("models");
});

test("an effort picked alone keeps the model of the settings for the task", () => {
  render(<Harness initial={[VEILLE]} />);
  choose("Effort", /Low/);
  expect(tasks[0].choice).toMatchObject({ profile: "grand", model: "grand-1", effort: "low" });
});

test("a task whose connection was removed says so", () => {
  const choice = { profile: "parti", model: "vieux-1", effort: "high" } as ScheduledTask["choice"];
  render(<Harness initial={[{ ...VEILLE, choice }]} />);
  expect(screen.getByRole("note").textContent).toContain("« vieux-1 »");
});

test("a task starts in the project picked for it, when there are projects", () => {
  const { unmount } = render(<Harness initial={[VEILLE]} />);
  expect(screen.queryByTitle("Projet")).toBeNull();
  unmount();

  render(<Harness initial={[VEILLE]} projects={["Veille", "Site perso"]} />);
  expect(screen.getByTitle("Projet").textContent).toBe("Aucun projet");
  choose("Projet", /Site perso/);
  expect(tasks[0].project).toBe("Site perso");
  choose("Projet", /Aucun projet/);
  expect(tasks[0].project).toBe("");
});

test("a task follows the approval of the settings unless it is given its own", () => {
  render(<Harness initial={[VEILLE]} />);
  const menu = "Validation des actions";
  expect(screen.getByTitle(menu).textContent).toBe("Valider les modifscomme mes réglages");
  expect(tasks[0].approval).toBeNull();
  expect(screen.queryByRole("note")).toBeNull();

  // Acting alone is said in the form, before the task is saved.
  choose(menu, /Sans validation/);
  expect(tasks[0].approval).toBe("auto_all");
  expect(screen.getByRole("note").textContent).toContain("agira seule");

  choose(menu, /Valider les modifications/);
  expect(tasks[0].approval).toBe("auto_safe");
  expect(screen.queryByRole("note")).toBeNull();
  choose(menu, /Comme mes réglages/);
  expect(tasks[0].approval).toBeNull();
});

test("the last day of a task stays, and a cleared time keeps the one it had", () => {
  render(<Harness initial={[{ ...VEILLE, days: [3] }]} />);
  fireEvent.click(screen.getByRole("button", { name: "Mer" }));
  fireEvent.change(screen.getByLabelText("Heure de la tâche 1"), { target: { value: "" } });
  expect(tasks[0]).toMatchObject({ days: [3], time: "09:00" });
});

test("a task can repeat by the hour, be switched off and be removed", () => {
  render(<Harness initial={[VEILLE, { ...VEILLE, id: "autre", name: "Autre" }]} />);
  fireEvent.click(screen.getAllByRole("radio", { name: "À intervalle" })[0]);
  fireEvent.change(screen.getByLabelText("Intervalle en heures de la tâche 1"), {
    target: { value: "6" },
  });
  expect(screen.queryByLabelText("Heure de la tâche 1")).toBeNull();
  expect(screen.getByText(/Toutes les 6 heures/)).toBeTruthy();
  fireEvent.click(screen.getAllByRole("switch", { name: "Active" })[0]);
  expect(tasks[0]).toMatchObject({ id: "veille", repeat: "hours", hours: 6, enabled: false });

  fireEvent.click(screen.getByRole("button", { name: "Supprimer la tâche 1" }));
  expect(tasks.map((task) => task.id)).toEqual(["autre"]);
});

test("each task shows where its last start stands, up to its end", async () => {
  const at = new Date(2026, 11, 7, 9, 0).getTime();
  vi.mocked(api.getTaskRuns).mockResolvedValue({
    veille: { at, session_id: "s1", state: "running", error: null },
    panne: { at, session_id: null, state: "failed", error: "Le serveur local est arrêté." },
  });
  vi.useFakeTimers({ shouldAdvanceTime: true });
  render(<Harness initial={[VEILLE, { ...VEILLE, id: "panne" }, { ...VEILLE, id: "neuve" }]} />);
  await screen.findByText(/^En cours depuis le 7 déc., 09:00/);
  const failed = screen.getByText("Échec, lancée le 7 déc., 09:00 : Le serveur local est arrêté.");
  expect(failed.className).toContain("is-failed");
  expect(screen.getByText("Jamais lancée")).toBeTruthy();

  vi.mocked(api.getTaskRuns).mockResolvedValue({
    veille: { at, session_id: "s1", state: "done", error: null },
  });
  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(screen.getByText("Terminée, lancée le 7 déc., 09:00")).toBeTruthy();
  vi.useRealTimers();
});

test("a task is started now as the form has it, and a refusal is shown", async () => {
  vi.mocked(api.runTaskNow).mockResolvedValueOnce("s9").mockRejectedValueOnce("Crédit épuisé");
  render(<Harness initial={[VEILLE, { ...VEILLE, id: "vide", prompt: " " }]} />);
  const [first, empty] = screen.getAllByRole("button", { name: "Lancer maintenant" });
  // Nothing to ask yet: nothing to start.
  expect((empty as HTMLButtonElement).disabled).toBe(true);

  fireEvent.change(screen.getByLabelText("Demande de la tâche 1"), {
    target: { value: "Résume tout." },
  });
  fireEvent.click(first);

  // Its last start is read again, and shown in place of the launch.
  await waitFor(() => expect(api.getTaskRuns).toHaveBeenCalledTimes(2));
  expect(screen.queryByText("Lancement")).toBeNull();
  // The request just typed, not the one saved.
  expect(api.runTaskNow).toHaveBeenCalledWith(expect.objectContaining({ prompt: "Résume tout." }));

  fireEvent.click(first);
  const refusal = await screen.findByText("Crédit épuisé");
  expect(refusal.className).toContain("is-failed");
});

test("a task can wait for a file dropped in a folder", async () => {
  vi.mocked(api.pickFolder).mockResolvedValue("/Users/moi/Factures");
  render(<Harness initial={[VEILLE]} />);
  fireEvent.click(screen.getByRole("radio", { name: "Fichier déposé" }));
  expect(screen.getByText("Dès qu'un fichier arrive : choisis le dossier")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Choisir" }));
  await waitFor(() => expect(tasks[0].folder).toBe("/Users/moi/Factures"));
  fireEvent.change(screen.getByLabelText("Noms de fichier de la tâche 1"), {
    target: { value: "*.pdf" },
  });
  expect(tasks[0]).toMatchObject({ repeat: "file", pattern: "*.pdf" });
  expect(screen.getByText("Dès qu'un fichier *.pdf arrive dans Factures")).toBeTruthy();
});
