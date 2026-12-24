import { useEffect, useRef, type PointerEvent } from "react";
import { ChevronDown, SquareTerminal, X } from "lucide-react";
import { endTerminal, showTerminal } from "../../lib/terminals";

/** The user's own terminal, under the conversation, in its folder. */
export default function TerminalPanel({
  sessionId,
  folder,
  onHide,
}: {
  sessionId: string;
  folder: string;
  onHide: () => void;
}) {
  const panel = useRef<HTMLElement>(null);
  const host = useRef<HTMLDivElement>(null);
  const hide = useRef(onHide);
  useEffect(() => {
    hide.current = onHide;
  });

  useEffect(() => {
    const terminal = showTerminal(sessionId, host.current!);
    terminal.onEnd = () => hide.current();
    terminal.term.focus();
    const observer = new ResizeObserver(() => terminal.fit.fit());
    observer.observe(host.current!);
    return () => {
      observer.disconnect();
      terminal.onEnd = undefined;
      terminal.box.remove();
    };
  }, [sessionId]);

  const drag = (press: PointerEvent<HTMLElement>) => {
    const edge = press.currentTarget;
    const from = panel.current!.offsetHeight;
    const move = (event: globalThis.PointerEvent) => {
      panel.current!.style.height = `${from + press.clientY - event.clientY}px`;
    };
    edge.setPointerCapture(press.pointerId);
    edge.addEventListener("pointermove", move);
    edge.addEventListener(
      "lostpointercapture",
      () => edge.removeEventListener("pointermove", move),
      { once: true },
    );
  };

  return (
    <section className="terminal" aria-label="Terminal" ref={panel}>
      <div className="terminal__edge" title="Glisse pour changer la hauteur" onPointerDown={drag} />
      <header className="terminal__head">
        <SquareTerminal size={14} aria-hidden />
        <h2 title={folder}>{folder}</h2>
        <button
          type="button"
          className="icon-button"
          onClick={onHide}
          title="Masquer : ce qui tourne continue"
          aria-label="Masquer le terminal"
        >
          <ChevronDown size={15} aria-hidden />
        </button>
        <button
          type="button"
          className="icon-button"
          onClick={() => {
            endTerminal(sessionId);
            onHide();
          }}
          title="Fermer : ce qui tourne s'arrête"
          aria-label="Fermer le terminal"
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      <div className="terminal__host" ref={host} />
    </section>
  );
}
