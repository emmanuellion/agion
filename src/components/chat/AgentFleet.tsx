import { useEffect, useRef, useState } from "react";
import { Check, ChevronRight, X } from "lucide-react";
import type { AgentStep, SubAgent } from "../../lib/agents";
import { EFFORTS } from "../../lib/efforts";
import { cn, formatDuration, formatNumber, plural } from "../../lib/format";
import { told } from "../../lib/i18n";
import { Markdown } from "./Markdown";

/** Lengths of the time scale, in seconds: it holds still, then makes room at once. */
const SCALES = [15, 30, 60, 120, 300, 600, 1200, 1800, 3600];

const isOver = (agent: SubAgent) => agent.state === "done" || agent.state === "failed";

/** « High », « Max »: the effort as the menus name it. */
function effortLabel(effort: string | null): string {
  return EFFORTS.find((item) => item.id === effort)?.label ?? effort ?? "";
}

/** « 42 s », « 1 min 05 s »: whole seconds, for a clock that runs. */
function clock(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds} s`;
  const rest = seconds % 60;
  return `${Math.floor(seconds / 60)} min${rest ? ` ${String(rest).padStart(2, "0")} s` : ""}`;
}

/** The time, read again while something moves. */
function useNow(moving: boolean): number {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    if (!moving) return;
    setNow(Date.now());
    const timer = window.setInterval(() => setNow(Date.now()), 250);
    return () => window.clearInterval(timer);
  }, [moving]);
  return now;
}

/** What a sub-agent is doing, in words and as the movement of its dots. */
function doing(agent: SubAgent, waiting: boolean) {
  const open = [...agent.steps].reverse().find((step) => step.duration === null);
  if (agent.state === "queued") return { look: "queued", words: "Attend son tour" };
  if (agent.state === "failed") return { look: "failed", words: told(agent.answer) || "Échec" };
  if (agent.state === "done") return { look: "done", words: agent.answer };
  if (open?.asks && waiting) {
    return { look: "waiting", words: `Attend ton accord : ${told(open.summary)}` };
  }
  if (open) return { look: "acting", risk: open.risk, words: told(open.summary) };
  if (agent.text) return { look: "writing", words: "Rédige" };
  return { look: "thinking", words: "Réfléchit" };
}

/**
 * The sub-agents of one step, on a common time scale: a lane each, a block per
 * action, coloured by its kind. A lane opens on what its agent did and found.
 */
export function AgentFleet({
  agents,
  waiting = false,
  onOpenPath,
}: {
  agents: SubAgent[];
  /** The run waits for the user's approval. */
  waiting?: boolean;
  onOpenPath: (path: string) => void;
}) {
  const over = agents.filter(isOver).length;
  const live = over < agents.length;
  const now = useNow(live);
  const starts = agents.flatMap((agent) => agent.startedAt ?? []);
  const origin = starts.length > 0 ? Math.min(...starts) : now;
  const end = Math.max(origin, ...agents.map((agent) => agent.endedAt ?? (live ? now : origin)));
  const elapsed = end - origin;
  const scale =
    SCALES.find((seconds) => seconds * 1000 > elapsed) ?? Math.ceil(elapsed / 900_000) * 900;
  const span = live ? scale * 1000 : Math.max(elapsed, 1);
  const actions = agents.reduce((total, agent) => total + agent.steps.length, 0);
  const failed = agents.filter((agent) => agent.state === "failed").length;

  return (
    <section className={cn("fleet", live && "is-live")} aria-label="Subagents">
      <header className="fleet__head">
        <h3>
          {live
            ? `${plural(agents.length - over, "agent")} au travail`
            : plural(agents.length, "agent")}
        </h3>
        {live && over > 0 && (
          <span className="fleet__over">
            {plural(over, "fini")} sur {agents.length}
          </span>
        )}
        {failed > 0 && <span className="tool__failed">{plural(failed, "échec")}</span>}
        <span className="fleet__figures">
          {actions > 0 && `${plural(actions, "action")}, `}
          {clock(elapsed)}
        </span>
      </header>
      <ul>
        {agents.map((agent) => (
          <Lane
            key={agent.id}
            agent={agent}
            now={now}
            origin={origin}
            span={span}
            waiting={waiting}
            onOpenPath={onOpenPath}
          />
        ))}
      </ul>
      <div className="fleet__scale" aria-hidden>
        <span>0</span>
        <span>{clock(span)}</span>
      </div>
    </section>
  );
}

function Lane({
  agent,
  now,
  origin,
  span,
  waiting,
  onOpenPath,
}: {
  agent: SubAgent;
  now: number;
  origin: number;
  span: number;
  waiting: boolean;
  onOpenPath: (path: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const { look, risk, words } = doing(agent, waiting);
  const start = agent.startedAt ?? now;
  const end = agent.endedAt ?? Math.max(now, start);
  const at = (time: number) => `${Math.min(100, Math.max(0, ((time - origin) / span) * 100))}%`;
  const wide = (ms: number) => `${Math.min(100, (Math.max(0, ms) / span) * 100)}%`;

  return (
    <li className={cn("lane", `is-${look}`)}>
      <button
        type="button"
        className="lane__head"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
      >
        <Glyph look={look} risk={risk} />
        <span className="lane__task">{agent.task.split("\n")[0]}</span>
        {agent.model && (
          <span
            className="lane__model"
            title={`Model ${agent.model}${agent.effort ? `, effort ${effortLabel(agent.effort)}` : ""}`}
          >
            {agent.model}
            {agent.effort && <span className="lane__effort">{effortLabel(agent.effort)}</span>}
          </span>
        )}
        <span className="lane__time">{agent.startedAt !== null && clock(end - start)}</span>
        <ChevronRight size={14} className={cn("tool__chevron", open && "is-open")} aria-hidden />
        {/* Another action comes in with a movement: the key changes with the words. */}
        <span className="lane__doing" key={words}>
          {words.split("\n")[0]}
        </span>
        <span className="lane__track" aria-hidden>
          {agent.startedAt !== null && (
            <span className="lane__life" style={{ left: at(start), width: wide(end - start) }} />
          )}
          {agent.steps.map((step) => (
            <span
              key={step.id}
              className={cn(
                "lane__step",
                `risk-${step.risk}`,
                step.failed && "is-failed",
                step.duration === null && "is-open",
              )}
              title={`${told(step.summary)}${step.duration === null ? "" : `, ${formatDuration(step.duration)}`}`}
              style={{ left: at(step.at), width: wide(step.duration ?? end - step.at) }}
            />
          ))}
          {agent.state === "working" && <span className="lane__now" style={{ left: at(end) }} />}
        </span>
      </button>
      {open && <LaneDetail agent={agent} onOpenPath={onOpenPath} />}
    </li>
  );
}

/** Nine dots that move the way the agent works. */
function Glyph({ look, risk }: { look: string; risk?: AgentStep["risk"] }) {
  if (look === "done" || look === "failed") {
    const Icon = look === "done" ? Check : X;
    return (
      <Icon
        size={16}
        className="lane__end"
        role="img"
        aria-label={look === "done" ? "Fini" : "Échec"}
      />
    );
  }
  return (
    <span className={cn("glyph", risk && `risk-${risk}`)} aria-hidden>
      {Array.from({ length: 9 }, (_, index) => (
        <i key={index} />
      ))}
    </span>
  );
}

function LaneDetail({
  agent,
  onOpenPath,
}: {
  agent: SubAgent;
  onOpenPath: (path: string) => void;
}) {
  const writing = agent.text || agent.reasoning;
  return (
    <div className="lane__body">
      {/* A short one is already whole on the lane. */}
      {(agent.task.length > 60 || agent.task.includes("\n")) && (
        <p className="lane__mission">{agent.task}</p>
      )}
      {agent.steps.length > 0 && (
        <Following className="lane__steps" on={agent.steps.length}>
          <ol>
            {agent.steps.map((step) => (
              <li key={step.id}>
                <span className={cn("lane__mark", `risk-${step.risk}`)} aria-hidden />
                <span className="lane__summary" title={told(step.summary)}>
                  {told(step.summary)}
                </span>
                {step.failed && <span className="tool__failed">Échec</span>}
                <span className="lane__time">
                  {step.duration === null ? "en cours" : formatDuration(step.duration)}
                </span>
              </li>
            ))}
          </ol>
        </Following>
      )}
      {!isOver(agent) && writing && (
        <Following className="lane__writing" on={writing}>
          {writing}
        </Following>
      )}
      {agent.answer &&
        (agent.state === "failed" ? (
          <p className="lane__error">{agent.answer}</p>
        ) : (
          <div className="lane__answer">
            <Markdown onOpenPath={onOpenPath}>{agent.answer}</Markdown>
          </div>
        ))}
      {agent.usage ? (
        <p
          className="lane__tokens"
          title={`Tokens ajoutés à la conversation par ce subagent : ${formatNumber(agent.usage.prompt_tokens)} en entrée, ${formatNumber(agent.usage.completion_tokens)} en sortie${agent.usage.cached_tokens ? `, dont ${formatNumber(agent.usage.cached_tokens)} lus en cache` : ""}.`}
        >
          Ajouté : {formatNumber(agent.usage.prompt_tokens)} entrée ·{" "}
          {formatNumber(agent.usage.completion_tokens)} sortie
          {agent.usage.cached_tokens > 0 &&
            ` · ${formatNumber(agent.usage.cached_tokens)} en cache`}
        </p>
      ) : (
        agent.tokens !== null && (
          <p className="lane__tokens">{formatNumber(agent.tokens)} tokens utilisés</p>
        )
      )}
    </div>
  );
}

/** A box that stays at its end while it grows, unless the user scrolled up in it. */
function Following({
  className,
  on,
  children,
}: {
  className: string;
  on: unknown;
  children: React.ReactNode;
}) {
  const box = useRef<HTMLDivElement>(null);
  const follows = useRef(true);
  useEffect(() => {
    if (follows.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [on]);
  return (
    <div
      className={className}
      ref={box}
      onScroll={({ currentTarget: el }) => {
        follows.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
    >
      {children}
    </div>
  );
}
