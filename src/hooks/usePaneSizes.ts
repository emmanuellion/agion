import {
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type RefObject,
} from "react";
import { resized, storedSizes, storeSizes, type Split, type Widths } from "../lib/splits";

/** How far an arrow key moves an edge, in pixels. */
const STEP = 40;

/** They keep their proportions when the window changes, down to the least width. */
function styleOf({ widths, scrolls }: Widths, index: number): CSSProperties {
  const width = Math.floor(widths[index]);
  return { flex: `${width} 1 ${width}px`, minWidth: scrolls ? `${width}px` : "" };
}

/** Widths of the conversations side by side in `row`, set by dragging the edges between them. */
export function usePaneSizes(row: RefObject<HTMLElement | null>, panes: string[], splits: Split[]) {
  const [sizes, setSizes] = useState(storedSizes);
  const group = panes.join(" ");
  const own = sizes[group]?.widths?.length === panes.length ? sizes[group] : undefined;

  const measure = () => {
    const shown = [...row.current!.querySelectorAll<HTMLElement>(":scope > main")];
    const widths = shown.map((pane) => pane.getBoundingClientRect().width);
    // The edges themselves are one pixel each.
    return { shown, widths, room: row.current!.clientWidth - shown.length + 1 };
  };

  /** Without widths, they are all as wide again. */
  const keep = (next?: Widths) => {
    const groups = new Set(splits.map((split) => split.join(" ")));
    const others = Object.entries(sizes).filter(([key]) => groups.has(key) && key !== group);
    const all = Object.fromEntries(next ? [...others, [group, next]] : others);
    setSizes(all);
    storeSizes(all);
  };

  const onPointerDown = (press: PointerEvent<HTMLElement>, at: number) => {
    if (press.button !== 0) return;
    const edge = press.currentTarget;
    const { shown, widths, room } = measure();
    let next: Widths | undefined;
    // Drawn straight on the page, and kept at the end: the messages are not rendered at each move.
    const move = (event: globalThis.PointerEvent) => {
      next = resized(widths, at, event.clientX - press.clientX, room);
      for (const [index, pane] of shown.entries()) Object.assign(pane.style, styleOf(next, index));
    };
    const end = () => {
      edge.removeEventListener("pointermove", move);
      edge.removeEventListener("lostpointercapture", end);
      if (next) keep(next);
    };
    edge.setPointerCapture(press.pointerId);
    edge.addEventListener("pointermove", move);
    // Comes after a release, a cancel, or the edge leaving the page.
    edge.addEventListener("lostpointercapture", end);
  };

  const total = own?.widths.reduce((sum, width) => sum + width, 0) ?? 1;
  return {
    /** Undefined while they are all as wide. */
    style: (index: number) => (own ? styleOf(own, index) : undefined),
    /** What the edge on the right of the conversation at place `at` needs. */
    edge: (at: number) => ({
      "aria-valuenow": Math.round(((own?.widths[at] ?? 1 / panes.length) / total) * 100),
      onPointerDown: (press: PointerEvent<HTMLElement>) => onPointerDown(press, at),
      // Or the drag would select the text beside.
      onMouseDown: (event: MouseEvent) => event.preventDefault(),
      onDoubleClick: () => keep(),
      onKeyDown: ({ key }: KeyboardEvent) => {
        const by = key === "ArrowLeft" ? -STEP : key === "ArrowRight" ? STEP : 0;
        if (!by) return;
        const { widths, room } = measure();
        keep(resized(widths, at, by, room));
      },
    }),
  };
}
