import { fireEvent, within } from "@testing-library/react";

/** What the list of a Select offers, in order. Leaves it closed. */
export function choicesOf(box: HTMLElement): string[] {
  fireEvent.click(box);
  const names = within(box.parentElement!)
    .getAllByRole("option")
    .map((option) => option.textContent ?? "");
  fireEvent.click(box);
  return names;
}

/** Opens a Select and picks a choice by its text. */
export function choose(box: HTMLElement, name: string) {
  fireEvent.click(box);
  fireEvent.click(within(box.parentElement!).getByRole("option", { name }));
}
