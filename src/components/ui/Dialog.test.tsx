// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { Dialog } from "./Dialog";

afterEach(cleanup);

function setup() {
  render(
    <>
      <button type="button">Derrière</button>
      <Dialog label="Fenêtre" onClose={() => {}}>
        <button type="button" data-autofocus>
          Premier
        </button>
        <button type="button" disabled>
          Inactif
        </button>
        <button type="button">Dernier</button>
      </Dialog>
    </>,
  );
  return {
    first: screen.getByText("Premier"),
    last: screen.getByText("Dernier"),
  };
}

test("Tab on the last element goes back to the first one", () => {
  const { first, last } = setup();
  last.focus();
  fireEvent.keyDown(window, { key: "Tab" });
  expect(document.activeElement).toBe(first);
});

test("Shift+Tab on the first element goes to the last one", () => {
  const { first, last } = setup();
  expect(document.activeElement).toBe(first);
  fireEvent.keyDown(window, { key: "Tab", shiftKey: true });
  expect(document.activeElement).toBe(last);
});

test("Tab between two inner elements is left to the browser", () => {
  const { first } = setup();
  const event = new KeyboardEvent("keydown", { key: "Tab", cancelable: true });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  expect(document.activeElement).toBe(first);
});

test("only the topmost dialog keeps the focus", () => {
  render(
    <>
      <Dialog label="Parent" onClose={() => {}}>
        <button type="button">Parent</button>
      </Dialog>
      <Dialog label="Confirmation" onClose={() => {}}>
        <button type="button" data-autofocus>
          Annuler
        </button>
        <button type="button">Confirmer</button>
      </Dialog>
    </>,
  );
  screen.getByText("Confirmer").focus();
  fireEvent.keyDown(window, { key: "Tab" });
  expect(document.activeElement).toBe(screen.getByText("Annuler"));
});

test("Tab skips buttons taken out of the tab order", () => {
  render(
    <Dialog label="Palette" onClose={() => {}}>
      <input data-autofocus aria-label="Recherche" />
      <button type="button" tabIndex={-1}>
        Résultat
      </button>
    </Dialog>,
  );
  const input = screen.getByLabelText("Recherche");
  expect(document.activeElement).toBe(input);
  const event = new KeyboardEvent("keydown", { key: "Tab", cancelable: true });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(input);
});
