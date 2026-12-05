// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { SessionSummary } from "../../lib/types";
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

function setup() {
  const handlers = { onMove: vi.fn(), onRename: vi.fn(), onRenameCollection: vi.fn() };
  render(
    <Sidebar
      sessions={[session("a", "Site perso", "Web"), session("b", "Budget")]}
      currentId="a"
      running={false}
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
