// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { SessionSummary } from "../../lib/types";
import type { RunMark } from "../../hooks/useAgentRun";
import { Sidebar } from "./Sidebar";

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
  const handlers = { onMove: vi.fn(), onRename: vi.fn(), onRenameCollection: vi.fn() };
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
      onDelete={() => {}}
      onOpenSettings={() => {}}
      onOpenServer={() => {}}
      {...handlers}
    />,
  );
  return handlers;
}

afterEach(cleanup);

test("conversations are grouped under their collection", () => {
  setup();
  const toggle = screen.getByRole("button", { name: /^Web/ });
  const collection = toggle.closest("section")!;
  expect(within(collection).getByText("Site perso")).toBeTruthy();
  expect(within(collection).queryByText("Budget")).toBeNull();

  fireEvent.click(toggle);
  expect(within(collection).queryByText("Site perso")).toBeNull();
});

test("a conversation goes into a new collection typed in place", () => {
  const { onMove } = setup();
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("menuitem", { name: "Nouvelle collection" }));
  const input = screen.getByLabelText("Nom de la nouvelle collection");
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
  expect((screen.getByRole("menuitem", { name: "Supprimer" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Budget »" }));
  fireEvent.click(screen.getByRole("button", { name: "Actions pour « Site perso »" }));
  expect((screen.getByRole("menuitem", { name: "Supprimer" }) as HTMLButtonElement).disabled).toBe(false);
});
