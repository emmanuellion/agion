import { useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";

/** How far an arrow key moves the edge, in pixels. */
const STEP = 40;

/** Each has its own width: a tree does not need the room of a page. */
const LABELS = {
  narrow: "Largeur du panneau",
  wide: "Largeur du panneau",
  tree: "Largeur de l'arborescence",
};
type Kind = keyof typeof LABELS;

/** `panels.css` reads the width there, and holds the default and the limits. */
const variable = (kind: Kind) => `--width-${kind}`;
const storage = (kind: Kind) => `agion-width-${kind}`;

function stored(kind: Kind): number {
  try {
    return Number(localStorage.getItem(storage(kind))) || 0;
  } catch {
    return 0;
  }
}

function show(kind: Kind, width: number) {
  const { style } = document.documentElement;
  if (width > 0) style.setProperty(variable(kind), `${Math.round(width)}px`);
  else style.removeProperty(variable(kind));
}

/** The left edge of the element it is in: drag it to change its width, which is kept. */
export function PanelEdge({ kind }: { kind: Kind }) {
  const edge = useRef<HTMLDivElement>(null);
  /** Part of the window it takes, for a screen reader. */
  const [part, setPart] = useState(0);

  const measure = () => edge.current!.parentElement!.getBoundingClientRect().width;
  const read = () => setPart(Math.round((measure() / window.innerWidth) * 100));

  useLayoutEffect(() => {
    show(kind, stored(kind));
    read();
  }, [kind]);

  /** Zero: back to the default. */
  const keep = (width: number) => {
    show(kind, width);
    // The limits may have stopped it before.
    const kept = width && Math.round(measure());
    show(kind, kept);
    read();
    try {
      if (kept) localStorage.setItem(storage(kind), String(kept));
      else localStorage.removeItem(storage(kind));
    } catch {
      /* storage can be unavailable */
    }
  };

  const onPointerDown = (press: PointerEvent<HTMLDivElement>) => {
    if (press.button !== 0) return;
    const target = press.currentTarget;
    const start = measure();
    let next = 0;
    // Drawn without a render: the file beside may be long.
    const move = (event: globalThis.PointerEvent) => {
      next = Math.max(1, start + press.clientX - event.clientX);
      show(kind, next);
    };
    const end = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("lostpointercapture", end);
      if (next) keep(next);
    };
    target.setPointerCapture(press.pointerId);
    target.addEventListener("pointermove", move);
    // Comes after a release, a cancel, or the edge leaving the page.
    target.addEventListener("lostpointercapture", end);
  };

  return (
    <div
      ref={edge}
      className="panel__edge"
      role="separator"
      aria-orientation="vertical"
      aria-label={LABELS[kind]}
      aria-valuenow={part}
      title="Glisse pour changer la largeur, double-clique pour la remettre d'origine"
      tabIndex={0}
      onPointerDown={onPointerDown}
      // Or the drag would select the text beside.
      onMouseDown={(event) => event.preventDefault()}
      onDoubleClick={() => keep(0)}
      onKeyDown={({ key }: KeyboardEvent) => {
        if (key === "ArrowLeft") keep(measure() + STEP);
        if (key === "ArrowRight") keep(Math.max(1, measure() - STEP));
      }}
    />
  );
}
