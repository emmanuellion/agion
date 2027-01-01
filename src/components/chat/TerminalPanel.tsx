import { useEffect, useRef, useState, type PointerEvent } from "react";
import { Square, SquareTerminal, X } from "lucide-react";
import { useEvery } from "../../hooks/useEvery";
import { api } from "../../lib/api";
import { cn } from "../../lib/format";
import type { AgentCommand } from "../../lib/types";
import { endTerminal, showTerminal } from "../../lib/terminals";

// Colours and cursor moves a program writes for a real terminal.
// eslint-disable-next-line no-control-regex
const CODES = /\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\))/g;

/** What a command of the agent writes, kept at its end unless the user scrolled up. */
function CommandOutput({ command }: { command: AgentCommand }) {
  const box = useRef<HTMLPreElement>(null);
  const atEnd = useRef(true);
  useEffect(() => {
    if (atEnd.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [command.output]);
  return (
    <pre
      className="terminal__output"
      tabIndex={0}
      ref={box}
      onScroll={({ currentTarget: at }) => {
        atEnd.current = at.scrollHeight - at.scrollTop - at.clientHeight < 24;
      }}
    >
      {`$ ${command.command}\n${command.output.replace(CODES, "")}`}
      {!command.running && `\n(terminée, code ${command.exit_code ?? "inconnu"})`}
    </pre>
  );
}

/** Under the conversation: the user's own terminal, in its folder, and what the agent left running. */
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

  const [commands, setCommands] = useState<AgentCommand[]>([]);
  /** Command of the agent on screen; null for the user's shell. */
  const [tab, setTab] = useState<number | null>(null);
  useEvery(
    async (current) => {
      const found = await api.agentCommands(sessionId).catch(() => null);
      if (!found || !current()) return;
      setCommands(found);
      // Forgotten since: the shell rather than an empty panel.
      setTab((shown) => (found.some((one) => one.job_id === shown) ? shown : null));
    },
    1000,
    [sessionId],
  );
  const command = commands.find((one) => one.job_id === tab);
  const [refused, setRefused] = useState(false);
  useEffect(() => {
    if (!refused) return;
    const timer = window.setTimeout(() => setRefused(false), 4000);
    return () => window.clearTimeout(timer);
  }, [refused]);

  useEffect(() => {
    if (tab !== null) return;
    const terminal = showTerminal(sessionId, host.current!);
    terminal.onEnd = () => hide.current();
    terminal.onCopyRefused = () => setRefused(true);
    terminal.term.focus();
    const observer = new ResizeObserver(() => terminal.fit.fit());
    observer.observe(host.current!);
    return () => {
      observer.disconnect();
      terminal.onEnd = undefined;
      terminal.onCopyRefused = undefined;
      terminal.box.remove();
    };
  }, [sessionId, tab]);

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
        {(commands.length > 0 || tab !== null) && (
          <div className="terminal__tabs">
            <button
              type="button"
              className={cn(tab === null && "is-on")}
              aria-pressed={tab === null}
              onClick={() => setTab(null)}
            >
              Terminal
            </button>
            {commands.map((one) => (
              <button
                type="button"
                key={one.job_id}
                className={cn(tab === one.job_id && "is-on")}
                aria-pressed={tab === one.job_id}
                title={one.command}
                onClick={() => setTab(one.job_id)}
              >
                {one.command}
              </button>
            ))}
          </div>
        )}
        <h2 title={folder} role={refused ? "alert" : undefined}>
          {refused ? "Copie impossible : la sélection est gardée." : tab === null && folder}
        </h2>
        {(tab === null || command?.running) && (
          <button
            type="button"
            className="icon-button"
            onClick={() => {
              if (tab !== null) return void api.stopAgentCommand(tab).catch(() => undefined);
              endTerminal(sessionId);
              onHide();
            }}
            title="Arrêter ce qui tourne dans cet onglet"
            aria-label="Arrêter ce qui tourne dans cet onglet"
          >
            <Square size={13} aria-hidden />
          </button>
        )}
        <button
          type="button"
          className="icon-button"
          onClick={onHide}
          title="Fermer : ce qui tourne continue"
          aria-label="Fermer le terminal"
        >
          <X size={15} aria-hidden />
        </button>
      </header>
      {tab === null ? (
        <div className="terminal__host" ref={host} />
      ) : (
        command && <CommandOutput command={command} />
      )}
    </section>
  );
}
