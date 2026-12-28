// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, test } from "vitest";
import type { SpendLimit } from "../../lib/types";
import { SpendLimits } from "./SpendLimits";

afterEach(cleanup);

let last: SpendLimit[] = [];

function Harness({ initial = [] }: { initial?: SpendLimit[] }) {
  const [limits, setLimits] = useState(initial);
  last = limits;
  return <SpendLimits limits={limits} onChange={setLimits} />;
}

test("an alert and a stop are kept for one kind of work", () => {
  render(<Harness />);
  fireEvent.change(screen.getByLabelText("M'alerter à, un subagent"), { target: { value: "2" } });
  fireEvent.change(screen.getByLabelText("Arrêter à, un subagent"), { target: { value: "5" } });
  expect(last).toEqual([{ scope: "subagent", unit: "cost", alert: 2, stop: 5 }]);
});

test("another measure clears the amounts, and a day has no minutes", () => {
  render(<Harness initial={[{ scope: "goal", unit: "cost", alert: 3, stop: 9 }]} />);
  fireEvent.change(screen.getByLabelText("Mesure, un objectif"), { target: { value: "minutes" } });
  expect(last).toEqual([{ scope: "goal", unit: "minutes", alert: 0, stop: 0 }]);
  const day = screen.getByLabelText("Mesure, une journée");
  expect([...day.querySelectorAll("option")].map((item) => item.textContent)).toEqual([
    "Argent",
    "Tokens",
  ]);
});

test("an alert that would come after the stop is told", () => {
  render(<Harness initial={[{ scope: "day", unit: "tokens", alert: 900, stop: 500 }]} />);
  expect(screen.getByText(/L'alerte n'arrivera pas avant l'arrêt/)).toBeTruthy();
});
