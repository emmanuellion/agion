// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { CommandPalette, type PaletteAction } from "./CommandPalette";

afterEach(cleanup);

const ACTIONS: PaletteAction[] = [
  { id: "new", group: "Conversation", label: "Nouvelle conversation", run: () => {} },
  { id: "theme", group: "Affichage", label: "Thème sombre", run: () => {} },
  { id: "s1", group: "Conversations", label: "Budget 2026", searchOnly: true, run: () => {} },
];

test("conversations stay out of the list until something is typed, and groups get a heading", () => {
  render(<CommandPalette actions={ACTIONS} onClose={() => {}} />);
  const options = () => screen.getAllByRole("option");
  expect(options().map((option) => option.textContent)).toEqual([
    "Nouvelle conversation",
    "Thème sombre",
  ]);
  expect(options().map((option) => option.dataset.group)).toEqual(["Conversation", "Affichage"]);

  fireEvent.change(screen.getByRole("textbox"), { target: { value: "budget" } });
  expect(options().map((option) => option.textContent)).toEqual(["Budget 2026"]);
});
