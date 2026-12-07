// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { ServerStatus, SessionSummary } from "../../lib/types";
import type { RunMark } from "../../hooks/useAgentRun";
import { Sidebar } from "./Sidebar";

vi.mock("../../lib/api", () => ({
  api: { searchSessions: vi.fn(async () => [{ id: "b", snippet: "…la facture Dupont…" }]) },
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

function setup(runs: Record<string, RunMark> = {}) {
  const handlers = {
    onMove: vi.fn(),
    onRename: vi.fn(),
    onOpenProject: vi.fn(),
    onNewInProject: vi.fn(),
    onDelete: vi.fn(),
    onPin: vi.fn(),
  };
  render(
    <Sidebar
      sessions={[session("a", "Site perso", "Web"), session("b", "Budget")]}
      currentId="a"
      runs={runs}
      server={null}
      modelName="local"
      serviceName={null}
      onNew={() => {}}
      onSelect={() => {}}
      onOpenSettings={() => {}}
      onOpenServer={() => {}}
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
  expect(onMove).toHaveBeenCalledWith("b", "Finances");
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
      sessions={[session("a", "Site perso", "Web"), { ...session("b", "Budget"), pinned: true }]}
      currentId="a"
      runs={{}}
      server={null}
      modelName="local"
      serviceName={null}
      onNew={() => {}}
      onSelect={() => {}}
      onDelete={() => {}}
      onRename={() => {}}
      onMove={() => {}}
      onPin={onPin}
      onOpenProject={() => {}}
      onNewInProject={() => {}}
      onOpenSettings={() => {}}
      onOpenServer={() => {}}
    />,
  );
  const pinned = screen.getByRole("heading", { name: "Épinglées" }).parentElement as HTMLElement;
  expect(within(pinned).getByText("Budget")).toBeTruthy();
  expect(screen.getAllByText("Budget")).toHaveLength(1);

  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Désépingler" }));
  expect(onPin).toHaveBeenCalledWith("b", false);
});

test("the letter P pins from the menu", () => {
  const { onPin } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  expect(screen.getByRole("menuitem", { name: "Épingler" })).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), { key: "p" });
  expect(onPin).toHaveBeenCalledWith("b", true);
});

test("the credit of the service in use shows under the model, in red when it is low", () => {
  const props = {
    sessions: [session("a", "Site perso")],
    currentId: "a",
    runs: {},
    server: null,
    modelName: "deepseek-flash",
    serviceName: "DeepSeek",
    onNew: () => {},
    onSelect: () => {},
    onDelete: () => {},
    onRename: () => {},
    onMove: () => {},
    onPin: () => {},
    onOpenProject: () => {},
    onNewInProject: () => {},
    onOpenSettings: () => {},
    onOpenServer: () => {},
  };
  const { rerender } = render(
    <Sidebar {...props} credit={{ text: "8,43 $US", low: false, title: "Crédit restant." }} />,
  );
  expect(screen.getByText("8,43 $US").className).not.toContain("is-low");
  rerender(<Sidebar {...props} credit={{ text: "0,40 $US", low: true, title: "Crédit bas." }} />);
  expect(screen.getByText("0,40 $US").className).toContain("is-low");
  rerender(<Sidebar {...props} credit={null} />);
  expect(screen.queryByText(/\$US/)).toBeNull();
});

test("an unloaded local model says it comes back with the next message", () => {
  const server = { state: "stopped", unloaded: true } as unknown as ServerStatus;
  render(
    <Sidebar
      sessions={[session("a", "Site perso")]}
      currentId="a"
      runs={{}}
      server={server}
      modelName="olala"
      serviceName={null}
      onNew={() => {}}
      onSelect={() => {}}
      onDelete={() => {}}
      onRename={() => {}}
      onMove={() => {}}
      onPin={() => {}}
      onOpenProject={() => {}}
      onNewInProject={() => {}}
      onOpenSettings={() => {}}
      onOpenServer={() => {}}
    />,
  );
  expect(screen.getByText("Déchargé, rechargé au prochain message")).toBeTruthy();
});
