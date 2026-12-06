// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { Message, PlanItem } from "../../lib/types";
import { PlanPanel } from "./PlanPanel";

afterEach(cleanup);

function plan(items: PlanItem[], id = "p1"): Message[] {
  return [
    {
      id,
      role: "tool",
      content: JSON.stringify({ result: { items } }),
      created_at: 0,
      meta: { tool: "update_plan" },
    },
  ];
}

const STOPPED = plan([
  { text: "Lire le code", status: "done" },
  { text: "Écrire le test", status: "in_progress" },
  { text: "Corriger", status: "pending" },
]);

test("a step left in progress by a stopped run shows as interrupted, without a spinner", () => {
  const { container } = render(<PlanPanel messages={STOPPED} running={false} />);
  expect(container.querySelector(".spinner")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /Plan/ }));
  const step = screen.getByText("Écrire le test").closest("li");
  expect(step?.className).toBe("is-interrupted");
  expect(container.querySelector(".plan__count")?.textContent).toBe("1 sur 3, interrompu");
});

test("the step in progress keeps its spinner while the run goes on", () => {
  const { container } = render(<PlanPanel messages={STOPPED} running />);
  expect(container.querySelector(".plan__items .spinner")).not.toBeNull();
  expect(screen.getByText("Écrire le test").closest("li")?.className).toBe("is-in_progress");
  expect(screen.queryByRole("button", { name: "Fermer le plan" })).toBeNull();
});

test("an interrupted plan can be closed, and a new plan shows again", () => {
  const { rerender } = render(<PlanPanel messages={STOPPED} running={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Fermer le plan" }));
  expect(screen.queryByLabelText("Plan de la tâche")).toBeNull();

  rerender(<PlanPanel messages={[...STOPPED]} running={false} />);
  expect(screen.queryByLabelText("Plan de la tâche")).toBeNull();

  const next = plan([{ text: "Autre tâche", status: "pending" }], "p2");
  rerender(<PlanPanel messages={next} running={false} />);
  expect(screen.getByLabelText("Plan de la tâche")).toBeTruthy();
});

test("a plan stays unfolded while the run goes on and folds to one line once it stops", () => {
  const { container, rerender } = render(<PlanPanel messages={STOPPED} running />);
  expect(container.querySelector(".plan__items")).not.toBeNull();
  rerender(<PlanPanel messages={STOPPED} running={false} />);
  expect(container.querySelector(".plan__items")).toBeNull();
  expect(container.querySelector(".plan__current")?.textContent).toBe("Écrire le test");
});
