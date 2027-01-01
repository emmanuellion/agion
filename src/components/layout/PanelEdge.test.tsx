// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { PanelEdge } from "./PanelEdge";

afterEach(cleanup);

test("dragging the edge changes the width, which is kept until a double-click", () => {
  const shown = () => document.documentElement.style.getPropertyValue("--width-tree");
  const { unmount } = render(<PanelEdge kind="tree" />);
  const edge = screen.getByRole("separator");
  edge.setPointerCapture = () => {};
  // As the page would: 200 px, then what the edge asks, up to 400 px.
  edge.parentElement!.getBoundingClientRect = () =>
    new DOMRect(0, 0, Math.min(400, parseInt(shown()) || 200), 800);

  fireEvent(edge, new MouseEvent("pointerdown", { bubbles: true, clientX: 500 }));
  fireEvent(edge, new MouseEvent("pointermove", { clientX: 450 }));
  expect(shown()).toBe("250px");
  fireEvent(edge, new MouseEvent("pointermove", { clientX: 100 }));
  fireEvent(edge, new Event("lostpointercapture"));
  // Past the limit, what is kept is the width it really has.
  expect(shown()).toBe("400px");
  expect(localStorage.getItem("agion-width-tree")).toBe("400");

  unmount();
  document.documentElement.style.removeProperty("--width-tree");
  render(<PanelEdge kind="tree" />);
  expect(shown()).toBe("400px");
  fireEvent.doubleClick(screen.getByRole("separator"));
  expect(shown()).toBe("");
  expect(localStorage.getItem("agion-width-tree")).toBeNull();
});
