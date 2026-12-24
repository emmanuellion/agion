// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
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

test("a finished plan is hidden, even while the run goes on", () => {
  const finished = plan([
    { text: "Lire le code", status: "done" },
    { text: "Écrire le test", status: "done" },
  ]);
  const { rerender } = render(<PlanPanel messages={finished} running />);
  expect(screen.queryByLabelText("Plan de la tâche")).toBeNull();
  rerender(<PlanPanel messages={finished} running={false} />);
  expect(screen.queryByLabelText("Plan de la tâche")).toBeNull();
  // A new step brings the plan back.
  const next = plan(
    [
      { text: "Lire le code", status: "done" },
      { text: "Écrire le test", status: "done" },
      { text: "Corriger", status: "in_progress" },
    ],
    "p2",
  );
  rerender(<PlanPanel messages={next} running />);
  expect(screen.getByLabelText("Plan de la tâche")).toBeTruthy();
});

test("the list scrolls to keep the step in progress in view", () => {
  const items: PlanItem[] = Array.from({ length: 12 }, (_, index) => ({
    text: `Étape ${index + 1}`,
    status: index < 8 ? "done" : index === 8 ? "in_progress" : "pending",
  }));
  const scrollTo = vi.fn();
  const height = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "clientHeight");
  Object.defineProperty(HTMLElement.prototype, "clientHeight", {
    configurable: true,
    get(this: HTMLElement) {
      return this.classList.contains("plan__items") ? 100 : 0;
    },
  });
  HTMLElement.prototype.scrollTo = scrollTo;
  const rect = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      const list = this.classList.contains("plan__items");
      const top = list ? 0 : Array.from(this.parentElement?.children ?? []).indexOf(this) * 20;
      const h = list ? 100 : 20;
      return {
        top,
        bottom: top + h,
        height: h,
        left: 0,
        right: 0,
        width: 0,
        x: 0,
        y: top,
        toJSON: () => ({}),
      } as DOMRect;
    });

  render(<PlanPanel messages={plan(items)} running />);
  expect(scrollTo).toHaveBeenCalledTimes(1);
  // Step 9 starts at 160px: the list scrolls so it sits a third of the way down.
  expect(scrollTo.mock.calls[0][0]).toMatchObject({ top: 160 - 100 / 3 });

  rect.mockRestore();
  if (height) Object.defineProperty(HTMLElement.prototype, "clientHeight", height);
  delete (HTMLElement.prototype as { scrollTo?: unknown }).scrollTo;
});

test("a plan stays unfolded while the run goes on and folds to one line once it stops", () => {
  const { container, rerender } = render(<PlanPanel messages={STOPPED} running />);
  expect(container.querySelector(".plan__items")).not.toBeNull();
  rerender(<PlanPanel messages={STOPPED} running={false} />);
  expect(container.querySelector(".plan__items")).toBeNull();
  expect(container.querySelector(".plan__current")?.textContent).toBe("Écrire le test");
});
