// @vitest-environment jsdom
import { afterEach, expect, test } from "vitest";
import { isFreeEscape } from "./keyboard";

afterEach(() => (document.body.innerHTML = ""));

const press = (init: KeyboardEventInit = {}) =>
  new KeyboardEvent("keydown", { key: "Escape", ...init });

test("Escape stops the agent only when nothing else on screen wants it", () => {
  document.body.innerHTML = '<textarea id="box"></textarea><input id="other" />';
  const box = document.querySelector<HTMLElement>("#box")!;
  expect(isFreeEscape(press(), box)).toBe(true);
  box.focus();
  expect(isFreeEscape(press(), box)).toBe(true);
  expect(isFreeEscape(press({ repeat: true }), box)).toBe(false);
  expect(isFreeEscape(press({ key: "a" }), box)).toBe(false);

  document.querySelector<HTMLElement>("#other")!.focus();
  expect(isFreeEscape(press(), box)).toBe(false);

  box.focus();
  document.body.insertAdjacentHTML("beforeend", '<div role="menu"></div>');
  expect(isFreeEscape(press(), box)).toBe(false);
});
