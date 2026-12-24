import { useCallback, useRef, useState, type PointerEvent as Press, type RefObject } from "react";

/** Under this distance, a press is a click. */
const THRESHOLD = 6;

/** Where a conversation would go: before the one at place `at`, and the area that shows it. */
interface Slot {
  at: number;
  left: number;
  width: number;
}

interface Drag {
  id: string;
  title: string;
  /** Where it was picked up; the label then follows the pointer on its own. */
  x: number;
  y: number;
  /** Null outside of the target. */
  slot: Slot | null;
}

/** The gap between two conversations, or the edge, that is closest to `x`. */
function slotAt(target: HTMLElement, box: DOMRect, x: number): Slot {
  const shown = Array.from(target.querySelectorAll(":scope > main"), (pane) =>
    pane.getBoundingClientRect(),
  );
  const at = shown.filter((pane) => pane.left + pane.width / 2 < x).length;
  const gap = shown[at]?.left ?? box.right;
  const width = box.width / (shown.length + 1);
  // Over the gap, but whole on screen.
  return { at, width, left: Math.min(Math.max(gap - width / 2, box.left), box.right - width) };
}

/**
 * Drags a conversation of the list between those shown in `target`. Pointer events
 * and not the browser's drag and drop: under Windows the webview gives the
 * latter to the files dropped on the window.
 */
export function useSessionDrag(
  target: RefObject<HTMLElement | null>,
  onDrop: (id: string, at: number) => void,
) {
  const [drag, setDrag] = useState<Drag | null>(null);
  const label = useRef<HTMLDivElement>(null);
  const latest = useRef(onDrop);
  latest.current = onDrop;

  const start = useCallback(
    (press: Press, { id, title }: { id: string; title: string }) => {
      if (press.button !== 0) return;
      const from = { x: press.clientX, y: press.clientY };
      let state: "pressed" | "moving" | "cancelled" = "pressed";
      let slot: Slot | null = null;

      const move = ({ clientX: x, clientY: y }: PointerEvent) => {
        if (state === "cancelled") return;
        if (state === "pressed" && Math.hypot(x - from.x, y - from.y) < THRESHOLD) return;
        state = "moving";
        const box = target.current?.getBoundingClientRect();
        const inside = box && x >= box.left && x <= box.right && y >= box.top && y <= box.bottom;
        slot = inside ? slotAt(target.current!, box, x) : null;
        if (label.current) label.current.style.translate = `${x}px ${y}px`;
        const now = slot;
        setDrag((previous) =>
          previous && previous.slot?.at === now?.at ? previous : { id, title, x, y, slot: now },
        );
      };
      const end = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        window.removeEventListener("pointercancel", end);
        window.removeEventListener("keydown", key, true);
        setDrag(null);
      };
      const up = () => {
        if (state !== "pressed") {
          // The click that follows the release would open the conversation.
          const swallow = (click: MouseEvent) => click.stopPropagation();
          window.addEventListener("click", swallow, { capture: true, once: true });
          window.setTimeout(() => window.removeEventListener("click", swallow, true));
        }
        if (state === "moving" && slot) latest.current(id, slot.at);
        end();
      };
      const key = (event: KeyboardEvent) => {
        if (event.key !== "Escape" || state !== "moving") return;
        event.stopPropagation();
        state = "cancelled";
        setDrag(null);
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
      window.addEventListener("pointercancel", end);
      window.addEventListener("keydown", key, true);
    },
    [target],
  );

  return { drag, label, start };
}
