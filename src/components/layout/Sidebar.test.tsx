// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { ServerStatus, SessionSummary } from "../../lib/types";
import type { RunMark } from "../../hooks/useAgentRun";
import type { Split } from "../../lib/splits";
import { api } from "../../lib/api";
import { Sidebar } from "./Sidebar";
import { formatTokens } from "../../lib/usage";

vi.mock("../../lib/api", () => ({
  api: {
    searchSessions: vi.fn(async () => [{ id: "b", snippet: "…la facture Dupont…" }]),
    searchByMeaning: vi.fn(async () => []),
  },
  errorMessage: (cause: unknown) => String(cause),
}));

const session = (id: string, title: string, collection: string | null = null): SessionSummary => ({
  id,
  title,
  created_at: Date.now(),
  updated_at: Date.now(),
  message_count: 2,
  preview: "",
  collection,
});

/** What the list needs around it, when a test does not look at it. */
const NOTHING = {
  splits: [] as Split[],
  onNew: () => {},
  onNewChat: () => {},
  onSelect: () => {},
  onDelete: () => {},
  onDuplicate: () => {},
  onRename: () => {},
  onMove: () => {},
  onPin: () => {},
  onOpenProject: () => {},
  onNewInProject: () => {},
  onColor: () => {},
  onDrag: () => {},
  onBeside: () => {},
  onSeparate: () => {},
  onOpenSettings: () => {},
  onOpenServer: () => {},
};

function setup(
  runs: Record<string, RunMark> = {},
  splits: Split[] = [],
  sessions = [session("a", "Site perso", "Web"), session("b", "Budget")],
) {
  const handlers = {
    onSelect: vi.fn(),
    onMove: vi.fn(),
    onRename: vi.fn(),
    onOpenProject: vi.fn(),
    onNewInProject: vi.fn(),
    onDelete: vi.fn(),
    onDuplicate: vi.fn(),
    onPin: vi.fn(),
    onColor: vi.fn(),
    onDrag: vi.fn(),
    onBeside: vi.fn(),
    onSeparate: vi.fn(),
  };
  render(
    <Sidebar
      {...NOTHING}
      sessions={sessions}
      currentId="a"
      runs={runs}
      splits={splits}
      server={null}
      today={null}
      serviceName={null}
      {...handlers}
    />,
  );
  return handlers;
}

afterEach(cleanup);

test("a project offers a new conversation inside it and its settings", () => {
  const { onOpenProject, onNewInProject } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Nouvelle conversation dans « Web »" }));
  expect(onNewInProject).toHaveBeenCalledWith("Web");
  fireEvent.click(screen.getByRole("button", { name: "Réglages du projet « Web »" }));
  expect(onOpenProject).toHaveBeenCalledWith("Web");
});

test("conversations are grouped under their project", () => {
  setup();
  const toggle = screen.getByRole("button", { name: /^Web/ });
  const collection = toggle.closest("section")!;
  expect(within(collection).getByText("Site perso")).toBeTruthy();
  expect(within(collection).queryByText("Budget")).toBeNull();

  fireEvent.click(toggle);
  expect(within(collection).queryByText("Site perso")).toBeNull();
});

test("a conversation goes into a new project typed in place", () => {
  const { onMove } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Ranger dans un projet" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Nouveau projet" }));
  const input = screen.getByLabelText("Nom du nouveau projet");
  fireEvent.change(input, { target: { value: " Finances " } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onMove).toHaveBeenCalledWith(["b"], "Finances");
});

test("renaming from the menu edits the title in place", () => {
  const { onRename } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Renommer" }));
  const input = screen.getByLabelText("Titre de la conversation");
  fireEvent.change(input, { target: { value: "Budget 2027" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onRename).toHaveBeenCalledWith("b", "Budget 2027");
});

test("a conversation at work stays reachable, shows its state and cannot be deleted", () => {
  setup({ b: { state: "running" } });
  const open = screen.getByRole("button", { name: "Budget, en cours" }) as HTMLButtonElement;
  expect(open.disabled).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  expect((screen.getByRole("menuitem", { name: "Supprimer" }) as HTMLButtonElement).disabled).toBe(
    true,
  );
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Site perso »" }));
  expect((screen.getByRole("menuitem", { name: "Supprimer" }) as HTMLButtonElement).disabled).toBe(
    false,
  );
});

test("the letter shown in the menu deletes without a click, except while the conversation works", () => {
  const { onDelete } = setup({ a: { state: "running" } });
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Site perso »" }));
  fireEvent.keyDown(screen.getByRole("menu"), { key: "d" });
  expect(onDelete).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Site perso »" }));

  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.keyDown(screen.getByRole("menu"), { key: "d" });
  expect(onDelete).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("menu")).toBeNull();
});

test("the search finds words inside the messages and shows the passage", async () => {
  setup();
  fireEvent.change(screen.getByLabelText("Rechercher dans les conversations"), {
    target: { value: "dupont" },
  });
  await waitFor(() => expect(screen.getByText("…la facture Dupont…")).toBeTruthy());
  expect(screen.getByText("Budget")).toBeTruthy();
  expect(screen.queryByText("Site perso")).toBeNull();
});

test("a pinned conversation is listed once, at the top, and the menu unpins it", () => {
  const onPin = vi.fn();
  render(
    <Sidebar
      {...NOTHING}
      sessions={[session("a", "Site perso", "Web"), { ...session("b", "Budget"), pinned: true }]}
      currentId="a"
      runs={{}}
      server={null}
      today={null}
      serviceName={null}
      onPin={onPin}
    />,
  );
  const pinned = screen.getByRole("heading", { name: "Épinglées" }).parentElement as HTMLElement;
  expect(within(pinned).getByText("Budget")).toBeTruthy();
  expect(screen.getAllByText("Budget")).toHaveLength(1);

  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Désépingler" }));
  expect(onPin).toHaveBeenCalledWith(["b"], false);
});

test("the letter P pins from the menu", () => {
  const { onPin } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  expect(screen.getByRole("menuitem", { name: "Épingler" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "p" });
  expect(onPin).toHaveBeenCalledWith(["b"], true);
});

test("the credit of the service in use shows under the model, in red when it is low", () => {
  const props = {
    ...NOTHING,
    sessions: [session("a", "Site perso")],
    currentId: "a",
    runs: {},
    server: null,
    today: { tokens: 1_200_000, requests: 12, cost: { amount: 3.4, currency: "USD" } },
    serviceName: "DeepSeek",
  };
  const { rerender } = render(
    <Sidebar {...props} credit={{ text: "8,43 $US", low: false, title: "Crédit restant." }} />,
  );
  expect(screen.getByText("8,43 $US").className).not.toContain("is-low");
  // The day's cost is the big line, its tokens sit beside the credit.
  expect(screen.getByText("3,40 $US aujourd'hui")).toBeTruthy();
  expect(screen.getByText("1,2 M tokens")).toBeTruthy();
  rerender(<Sidebar {...props} credit={{ text: "0,40 $US", low: true, title: "Crédit bas." }} />);
  expect(screen.getByText("0,40 $US").className).toContain("is-low");
  rerender(<Sidebar {...props} credit={null} />);
  expect(screen.queryByText("8,43 $US")).toBeNull();
  // The cost of the day stays, alone.
  expect(screen.getByText("3,40 $US aujourd'hui")).toBeTruthy();
  expect(screen.getByText("1,2 M tokens")).toBeTruthy();
});

test("without a price, the day shows its tokens; a day without use says so", () => {
  const props = {
    ...NOTHING,
    sessions: [session("a", "Site perso")],
    currentId: "a",
    runs: {},
    server: null,
    serviceName: "DeepSeek",
  };
  const { rerender } = render(
    <Sidebar {...props} today={{ tokens: 48_000, requests: 3, cost: null }} />,
  );
  // The compact number has a narrow space, which the screen reader reads as a space.
  const tokens = formatTokens(48_000).replace(/\s/g, " ");
  expect(screen.getByText(`${tokens} tokens aujourd'hui`)).toBeTruthy();
  expect(screen.getByText("DeepSeek")).toBeTruthy();
  rerender(<Sidebar {...props} today={{ tokens: 0, requests: 0, cost: null }} />);
  expect(screen.getByText("Aucun usage aujourd'hui")).toBeTruthy();
  // While the day is read, the line says what it is about to show.
  rerender(<Sidebar {...props} today={null} />);
  expect(screen.getByText("Aujourd'hui", { selector: ".sidebar__model-name" })).toBeTruthy();
});

test("an unloaded local model says it comes back with the next message", () => {
  const server = { state: "stopped", unloaded: true } as unknown as ServerStatus;
  render(
    <Sidebar
      {...NOTHING}
      sessions={[session("a", "Site perso")]}
      currentId="a"
      runs={{}}
      server={server}
      today={null}
      serviceName={null}
    />,
  );
  expect(screen.getByText("Déchargé, rechargé au prochain message")).toBeTruthy();
});

test("a double click on a conversation renames it in place", () => {
  const { onRename } = setup();
  fireEvent.doubleClick(screen.getByText("Budget"));
  const input = screen.getByLabelText("Titre de la conversation");
  fireEvent.change(input, { target: { value: "Budget 2027" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onRename).toHaveBeenCalledWith("b", "Budget 2027");
});

test("a conversation takes a colour of the list, or any other", () => {
  const { onColor } = setup();
  const menu = () =>
    fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  menu();
  fireEvent.click(screen.getByRole("menuitemradio", { name: "Vert" }));
  expect(onColor).toHaveBeenLastCalledWith("b", "#3f9d5a");
  menu();
  const other = screen.getByLabelText<HTMLInputElement>("Autre couleur");
  other.value = "#123456";
  other.dispatchEvent(new Event("change"));
  expect(onColor).toHaveBeenLastCalledWith("b", "#123456");
});

test("two conversations side by side make one block, and the menu separates them", () => {
  const { onSeparate, onBeside } = setup({}, [["b", "a"]]);
  const pair = screen.getByRole("group", { name: "Côte à côte : Budget et Site perso" });
  expect(within(pair).getByText("Site perso")).toBeTruthy();
  // Listed once: "Site perso" left the place it had in its project.
  expect(screen.getAllByText("Site perso")).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  expect(screen.queryByRole("menuitem", { name: "Ouvrir à côté" })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Séparer" }));
  expect(onSeparate).toHaveBeenCalledWith("b");
  expect(onBeside).not.toHaveBeenCalled();
});

test("a conversation opens beside the one on screen from its menu", () => {
  const { onBeside } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Ouvrir à côté" }));
  expect(onBeside).toHaveBeenCalledWith("b");
});

test("Ctrl and Shift clicks pick several conversations to act on together", () => {
  const list = ["a", "b", "c", "d"].map((id) => session(id, `Titre ${id}`));
  const { onSelect, onDelete, onPin, onDrag } = setup({}, [], list);
  const click = (id: string, keys = {}) => fireEvent.click(screen.getByText(`Titre ${id}`), keys);
  const deleted = () => {
    fireEvent.click(screen.getByRole("button", { name: "Supprimer la sélection" }));
    return onDelete.mock.lastCall![0].map((item: SessionSummary) => item.id);
  };

  // From the open one when nothing was clicked yet.
  click("c", { shiftKey: true });
  expect(deleted()).toEqual(["a", "b", "c"]);
  click("b", { ctrlKey: true });
  expect(deleted()).toEqual(["a", "c"]);
  // From the last one clicked, in both directions, in place of the previous range.
  click("d", { shiftKey: true });
  expect(deleted()).toEqual(["b", "c", "d"]);
  click("a", { shiftKey: true });
  expect(deleted()).toEqual(["a", "b"]);
  expect(onSelect).not.toHaveBeenCalled();
  fireEvent.pointerDown(screen.getByText("Titre a"), { ctrlKey: true });
  expect(onDrag).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Épingler la sélection" }));
  expect(onPin).toHaveBeenCalledWith(["a", "b"], true);
  expect(screen.queryByRole("toolbar")).toBeNull();

  // A plain click opens, and forgets the selection.
  click("b", { ctrlKey: true });
  click("d");
  expect(onSelect).toHaveBeenCalledWith("d");
  expect(screen.queryByRole("toolbar")).toBeNull();
});

test("Ctrl+Tab opens the next conversation of the list, Shift the previous one", () => {
  const { onSelect } = setup(
    {},
    [],
    [session("c", "C"), session("a", "A", "Web"), session("b", "B")],
  );
  // Shown in this order: a (its project comes first), c, b.
  fireEvent.keyDown(window, { key: "Tab", ctrlKey: true });
  expect(onSelect).toHaveBeenLastCalledWith("c");
  fireEvent.keyDown(window, { key: "Tab", ctrlKey: true, shiftKey: true });
  expect(onSelect).toHaveBeenLastCalledWith("b");
  fireEvent.keyDown(window, { key: "Tab" });
  expect(onSelect).toHaveBeenCalledTimes(2);
});

test("a right click deletes the conversation, or the whole selection it is part of", () => {
  const list = ["a", "b", "c"].map((id) => session(id, `Titre ${id}`));
  const { onDelete } = setup({}, [], list);
  const deleted = () => onDelete.mock.lastCall![0].map((item: SessionSummary) => item.id);
  fireEvent.click(screen.getByText("Titre a"), { ctrlKey: true });
  fireEvent.click(screen.getByText("Titre b"), { ctrlKey: true });
  fireEvent.contextMenu(screen.getByText("Titre b"));
  expect(screen.queryByRole("menuitem", { name: "Renommer" })).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Supprimer les 2 conversations" }));
  expect(deleted()).toEqual(["a", "b"]);

  // Outside the selection: that one only, and the selection is dropped.
  fireEvent.contextMenu(screen.getByText("Titre c"));
  expect(screen.queryByRole("toolbar")).toBeNull();
  fireEvent.click(screen.getByRole("menuitem", { name: "Supprimer" }));
  expect(deleted()).toEqual(["c"]);
});

test("a selection moves to a new project, and is not deleted while one of it works", () => {
  const { onMove, onDelete } = setup({ b: { state: "running" } });
  fireEvent.click(screen.getByText("Budget"), { ctrlKey: true });
  fireEvent.keyDown(screen.getByText("Budget"), { key: "Delete" });
  expect(onDelete).not.toHaveBeenCalled();
  fireEvent.click(screen.getByTitle("Ranger dans un projet"));
  fireEvent.click(screen.getByRole("button", { name: "Nouveau projet" }));
  const input = screen.getByLabelText("Nom du nouveau projet");
  fireEvent.change(input, { target: { value: "Finances" } });
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onMove).toHaveBeenCalledWith(["b"], "Finances");
});

test("lists apart the conversations close in meaning, without repeating one", async () => {
  vi.mocked(api.searchByMeaning).mockResolvedValue([
    { id: "a", snippet: "la page d'accueil" },
    { id: "b", snippet: "les dépenses du mois" },
  ]);
  setup();
  fireEvent.change(screen.getByLabelText("Rechercher dans les conversations"), {
    target: { value: "Dupont" },
  });
  const heading = await screen.findByText("Sens proche");
  const section = within(heading.closest("section") as HTMLElement);
  expect(section.getByText("Site perso")).toBeTruthy();
  expect(section.getByText("la page d'accueil")).toBeTruthy();
  expect(section.queryByText("Budget")).toBeNull();
  expect(screen.getAllByText("Budget")).toHaveLength(1);
});

test("keeps the results of the words when the search by meaning fails", async () => {
  vi.mocked(api.searchByMeaning).mockRejectedValue("en panne");
  setup();
  fireEvent.change(screen.getByLabelText("Rechercher dans les conversations"), {
    target: { value: "Dupont" },
  });
  expect(await screen.findByText(/n'a pas répondu/)).toBeTruthy();
  expect(screen.getByText("Budget")).toBeTruthy();
});
