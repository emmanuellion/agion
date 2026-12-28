import { Fragment, memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  ArrowDown,
  Check,
  Copy,
  FileText,
  GitBranch,
  History,
  Image as ImageIcon,
  RotateCw,
  Square,
  Volume2,
} from "lucide-react";
import type { Message } from "../../lib/types";
import type { LiveTurn } from "../../hooks/useAgentRun";
import { cn, formatTime } from "../../lib/format";
import { canSpeak, speak, stopSpeaking, useSpeaking } from "../../lib/speech";
import { Markdown } from "./Markdown";
import { ImageThumb } from "./Media";
import { workOf, type Undo, type Work } from "../../lib/work";
import { agentOf, inBackground, isAgentCall, toldByAgion, type SubAgent } from "../../lib/agents";
import { AgentFleet } from "./AgentFleet";
import { ToolGroup } from "./ToolRow";
import { WorkCard } from "./WorkCard";

type Block =
  | { kind: "user" | "assistant"; key: string; message: Message }
  | { kind: "tools"; key: string; messages: Message[]; told?: boolean }
  | { kind: "told"; key: string; text: string }
  | { kind: "agents"; key: string; agents: SubAgent[] }
  | { kind: "note"; key: string }
  | { kind: "work"; key: string; work: Work; from: number; to: number };

/**
 * Consecutive tool results are shown as one group under the turn that called them.
 * What a request gave is told after its answer, once it is over.
 */
function toBlocks(messages: Message[], running: boolean, noted: number | null): Block[] {
  const blocks: Block[] = [];
  let first = 0;
  let begins = 0;
  const placeNote = (before: number) => {
    if (noted === null || noted >= before) return;
    blocks.push({ kind: "note", key: `note-${noted}` });
    noted = null;
  };
  const endWork = (at: number) => {
    const work = workOf(messages.slice(first, at));
    if (work) {
      if (work.pictures.length > 0) {
        for (const block of blocks.slice(begins)) if (block.kind === "tools") block.told = true;
      }
      blocks.push({
        kind: "work",
        key: `work-${messages[first].id}`,
        work,
        from: messages[first].created_at,
        to: messages[at]?.created_at ?? Infinity,
      });
    }
    first = at;
    begins = blocks.length;
  };
  for (const [index, message] of messages.entries()) {
    if (message.role === "user" && index > 0 && !toldByAgion(message)) endWork(index);
    placeNote(message.created_at);
    if (toldByAgion(message)) {
      // The same request goes on.
      blocks.push({ kind: "told", key: message.id, text: message.content ?? "" });
      continue;
    }
    if (message.role === "tool") {
      const last = blocks[blocks.length - 1];
      if (isAgentCall(message.meta?.tool ?? message.name)) {
        const agent = agentOf(message);
        if (last?.kind === "agents") last.agents.push(agent);
        else
          blocks.push({ kind: "agents", key: fleetKey(messages[first], agent), agents: [agent] });
      } else if (last?.kind === "tools") last.messages.push(message);
      else blocks.push({ kind: "tools", key: message.id, messages: [message] });
    } else if (message.role === "user") {
      blocks.push({ kind: "user", key: message.id, message });
    } else if (message.role === "assistant" && (message.content || message.reasoning_content)) {
      blocks.push({ kind: "assistant", key: message.id, message });
    }
  }
  if (!running && messages.length > 0) endWork(messages.length);
  placeNote(Infinity);
  return blocks;
}

/** The same for a live sub-agent and its result. Local models reuse the ids of calls. */
const fleetKey = (request: Message | undefined, agent: SubAgent) =>
  `agents-${request?.id}-${agent.id}`;

/** Adds the sub-agents at work, next to those of the same step that are over. */
function withLive(blocks: Block[], messages: Message[], agents: SubAgent[]): Block[] {
  if (agents.length === 0) return blocks;
  const last = blocks[blocks.length - 1];
  if (last?.kind === "agents") {
    return [...blocks.slice(0, -1), { ...last, agents: [...last.agents, ...agents] }];
  }
  const request = [...messages].reverse().find((message) => message.role === "user");
  return [...blocks, { kind: "agents", key: fleetKey(request ?? messages[0], agents[0]), agents }];
}

const NO_AGENTS: SubAgent[] = [];

/** Blocks shown at first, and added by each "Messages précédents": thousands make the window lag. */
const PAGE = 80;

interface Props {
  sessionId: string | null;
  messages: Message[];
  live: LiveTurn | null;
  /** Sub-agents at work. */
  agents?: SubAgent[];
  running: boolean;
  /** The run waits for the user's approval. */
  waiting?: boolean;
  activity: string | null;
  error: string | null;
  empty: React.ReactNode;
  /** Shown among the messages, at the time it was asked for. The model never sees it. */
  note?: { at: number; content: React.ReactNode } | null;
  /** Changes when files may have changed. */
  revision?: number;
  onOpenPath: (path: string) => void;
  onShowPage?: (page: string) => void;
  onUndo?: (undo: Undo) => void;
  /** Goes back to just before this message of the user. */
  onRewind?: (message: Message) => void;
  /** Opens a copy of what came before this message, with its text to change. */
  onBranch?: (message: Message) => void;
  onRegenerate: () => void;
  onDismissError: () => void;
}

export function Thread({
  sessionId,
  messages,
  live,
  agents = NO_AGENTS,
  running,
  waiting = false,
  activity,
  error,
  empty,
  note = null,
  revision = 0,
  onOpenPath,
  onShowPage = () => {},
  onUndo = () => {},
  onRewind,
  onBranch,
  onRegenerate,
  onDismissError,
}: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [pinned, setPinned] = useState(true);
  // Those in the background have their result only once the run ends.
  const apart = agents.map((agent) => agent.id).join("\n");
  const noted = note?.at ?? null;
  const stored = useMemo(() => {
    const live = apart.split("\n");
    const kept = messages.filter(
      (message) => !live.includes(message.tool_call_id ?? "") || !inBackground(message),
    );
    return toBlocks(kept, running, noted);
  }, [messages, running, apart, noted]);
  const blocks = withLive(stored, messages, agents);
  // Only the end is drawn. The start holds still while the user reads higher up,
  // and catches up once they are back at the end.
  const latest = Math.max(0, blocks.length - PAGE);
  const [from, setFrom] = useState({ sessionId, at: latest });
  if (from.sessionId !== sessionId || from.at > latest || (pinned && latest - from.at > PAGE)) {
    setFrom({ sessionId, at: latest });
  }
  /** Distance to the end before earlier messages come in above: what is read stays in place. */
  const fromEnd = useRef<number | null>(null);
  const showEarlier = () => {
    const el = scroller.current;
    if (el) fromEnd.current = el.scrollHeight - el.scrollTop;
    setPinned(false);
    setFrom({ sessionId, at: Math.max(0, from.at - PAGE) });
  };
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && fromEnd.current !== null) el.scrollTop = el.scrollHeight - fromEnd.current;
    fromEnd.current = null;
  }, [from]);
  // The conversation seen at work: only its card comes in with a movement.
  const watched = useRef<string | null>(null);
  useEffect(() => {
    if (running) watched.current = sessionId;
    else if (watched.current !== sessionId) watched.current = null;
  }, [running, sessionId]);
  const lastAssistant = [...blocks].reverse().find((block) => block.kind === "assistant")?.key;

  const toBottom = () => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  };

  // "Derniers messages" glides down with an ease-in-out; any wheel, touch or key stops it.
  const glide = useRef(0);
  const stopGlide = () => cancelAnimationFrame(glide.current);
  const glideToBottom = () => {
    const el = scroller.current;
    if (!el) return;
    stopGlide();
    const from = el.scrollTop;
    const distance = el.scrollHeight - el.clientHeight - from;
    if (distance <= 0 || window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      toBottom();
      return;
    }
    // Longer trips take a little longer, never more than half a second.
    const duration = Math.min(500, 250 + distance / 8);
    const start = performance.now();
    const frame = (now: number) => {
      const t = Math.min(1, (now - start) / duration);
      const eased = t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2;
      // The target is read each frame: a streamed answer keeps growing.
      el.scrollTop = from + (el.scrollHeight - el.clientHeight - from) * eased;
      if (t < 1) glide.current = requestAnimationFrame(frame);
    };
    glide.current = requestAnimationFrame(frame);
  };
  useEffect(() => stopGlide, []);

  // Opening a conversation always starts at its end.
  useEffect(() => {
    setPinned(true);
  }, [sessionId]);

  useLayoutEffect(() => {
    if (pinned) toBottom();
  }, [pinned, messages, live, agents, activity, error]);

  // What was just asked for comes in at the end: go and see it.
  useEffect(() => {
    if (noted !== null) setPinned(true);
  }, [noted]);

  // A resized window or an opened side panel reflows the text: stay at the end.
  const pinnedRef = useRef(pinned);
  pinnedRef.current = pinned;
  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const observer = new ResizeObserver(() => {
      if (pinnedRef.current) toBottom();
    });
    observer.observe(el);
    // A picture read after its answer makes the messages longer.
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, []);

  return (
    <div
      className="thread"
      ref={scroller}
      onWheel={stopGlide}
      onTouchStart={stopGlide}
      onKeyDown={stopGlide}
      onScroll={(event) => {
        const el = event.currentTarget;
        setPinned(el.scrollHeight - el.scrollTop - el.clientHeight < 80);
      }}
    >
      <div className="thread__column">
        {blocks.length === 0 && !running && !error && empty}

        {from.at > 0 && (
          <button
            type="button"
            className="button button--small thread__earlier"
            onClick={showEarlier}
          >
            Messages précédents
          </button>
        )}

        {blocks.slice(from.at).map((block, position) => {
          const index = from.at + position;
          if (block.kind === "note") return <Fragment key={block.key}>{note?.content}</Fragment>;
          if (block.kind === "work") {
            const latest = index === blocks.length - 1;
            return (
              <WorkCard
                key={block.key}
                work={block.work}
                sessionId={sessionId}
                from={block.from}
                to={block.to}
                fresh={latest && watched.current === sessionId}
                revision={revision}
                onOpenPath={onOpenPath}
                onShowPage={onShowPage}
                onUndo={onUndo}
              />
            );
          }
          if (block.kind === "told") {
            const [title, ...rest] = block.text.replace("(Agion) ", "").split("\n");
            return (
              <details className="reasoning" key={block.key}>
                <summary>{title}</summary>
                <div className="reasoning__text">{rest.join("\n").trim()}</div>
              </details>
            );
          }
          if (block.kind === "agents") {
            return (
              <AgentFleet
                key={block.key}
                agents={block.agents}
                waiting={waiting}
                onOpenPath={onOpenPath}
              />
            );
          }
          if (block.kind === "tools") {
            return (
              <ToolGroup
                key={block.key}
                messages={block.messages}
                live={running && index === blocks.length - 1}
                told={block.told}
                onOpenPath={onOpenPath}
              />
            );
          }
          if (block.kind === "user") {
            const files = block.message.meta?.attachments ?? [];
            return (
              <div className="turn turn--user" key={block.key}>
                {files.length > 0 && (
                  <ul className="attachments attachments--sent" aria-label="Pièces jointes">
                    {files.map((file) => (
                      <li key={file.path}>
                        <button
                          type="button"
                          className="attachment"
                          onClick={() => onOpenPath(file.path)}
                          title={`Ouvrir ${file.name}`}
                        >
                          {file.image ? (
                            <ImageThumb
                              path={file.path}
                              sessionId={sessionId}
                              className="attachment__thumb"
                              fallback={<ImageIcon size={14} aria-hidden />}
                            />
                          ) : (
                            <FileText size={14} aria-hidden />
                          )}
                          <span className="attachment__name">{file.name}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
                {block.message.content && (
                  <div className="bubble" title={formatTime(block.message.created_at)}>
                    {block.message.content}
                  </div>
                )}
                {onRewind && !running && (
                  <div className="turn__actions">
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => onRewind(block.message)}
                      title="Remettre la conversation et les fichiers comme avant ce message"
                    >
                      <History size={13} aria-hidden />
                      Revenir ici
                    </button>
                    {onBranch && (
                      <button
                        type="button"
                        className="ghost"
                        onClick={() => onBranch(block.message)}
                        title="Reprendre d'ici dans une copie : cette conversation et les fichiers ne changent pas"
                      >
                        <GitBranch size={13} aria-hidden />
                        Dupliquer d'ici
                      </button>
                    )}
                  </div>
                )}
              </div>
            );
          }
          return (
            <AssistantTurn
              key={block.key}
              message={block.message}
              onOpenPath={onOpenPath}
              onRegenerate={block.key === lastAssistant && !running ? onRegenerate : undefined}
            />
          );
        })}

        {running && (
          <div className="turn turn--assistant" aria-live="polite">
            {live?.reasoning && (
              <Reasoning text={live.reasoning} open={!live.content} label="Thinking en cours" />
            )}
            {live?.content && (
              <Markdown onOpenPath={onOpenPath} live>
                {live.content}
              </Markdown>
            )}
            {/* The sub-agents say what they do themselves. */}
            {agents.length === 0 && (activity || !live?.content) && (
              <div className="activity">
                <span className="spinner" role="img" aria-label="L'agent travaille" />
                {activity ? <span className="activity__text">{activity}</span> : <WaitingWords />}
              </div>
            )}
          </div>
        )}

        {error && (
          <div className="thread__error" role="alert">
            <p>{error}</p>
            <div className="thread__error-actions">
              <button type="button" className="button button--small" onClick={onRegenerate}>
                <RotateCw size={13} aria-hidden />
                Relancer
              </button>
              <button type="button" className="link" onClick={onDismissError}>
                Masquer
              </button>
            </div>
          </div>
        )}
      </div>

      <button
        type="button"
        className={cn("thread__jump", !pinned && blocks.length > 0 && "is-visible")}
        onClick={glideToBottom}
        tabIndex={pinned ? -1 : 0}
        aria-hidden={pinned}
      >
        <ArrowDown size={14} aria-hidden />
        Derniers messages
      </button>
    </div>
  );
}

const WAITING_WORDS = [
  "Ça cogite…",
  "Ça mijote…",
  "Ça gamberge…",
  "Ça turbine…",
  "Ça carbure…",
  "Ça mouline…",
  "Ça phosphore…",
  "Ça bouillonne…",
  "Ça farfouille…",
  "Ça bricole…",
  "Ça tricote…",
  "Les neurones chauffent…",
  "Les idées s'assemblent…",
  "Le café coule…",
];

/** What shows while the model has written no answer yet: another word every few seconds. */
function WaitingWords() {
  const [index, setIndex] = useState(() => Math.floor(Math.random() * WAITING_WORDS.length));
  useEffect(() => {
    const timer = window.setInterval(
      // Any word but the one on screen.
      () =>
        setIndex(
          (current) =>
            (current + 1 + Math.floor(Math.random() * (WAITING_WORDS.length - 1))) %
            WAITING_WORDS.length,
        ),
      4000,
    );
    return () => window.clearInterval(timer);
  }, []);
  // Hidden from screen readers, which would read each of them out: the spinner has a name.
  return (
    <span key={index} className="activity__text activity__text--word" aria-hidden>
      {WAITING_WORDS[index]}
    </span>
  );
}

/** `open` is given while the text is being written: it then follows its end. */
function Reasoning({ text, open, label }: { text: string; open?: boolean; label: string }) {
  const box = useRef<HTMLDivElement>(null);
  // Scrolling up to read stops it, going back to the end resumes it.
  const follows = useRef(true);
  useLayoutEffect(() => {
    if (open && follows.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [open, text]);
  return (
    <details className="reasoning" open={open}>
      <summary>{label}</summary>
      <div
        className="reasoning__text"
        ref={box}
        onScroll={({ currentTarget: el }) => {
          follows.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
        }}
      >
        {text}
      </div>
    </details>
  );
}

// Memoised so a streamed token does not re-parse the Markdown of finished answers.
const AssistantTurn = memo(function AssistantTurn({
  message,
  onOpenPath,
  onRegenerate,
}: {
  message: Message;
  onOpenPath: (path: string) => void;
  onRegenerate?: () => void;
}) {
  const [copied, setCopied] = useState(false);
  /** Why the answer cannot be read aloud, shown for a moment. */
  const [mute, setMute] = useState<string | null>(null);
  const reading = useSpeaking() === message.id;
  const content = message.content ?? "";
  // Out of sight, nothing would stop the voice any more.
  useEffect(() => () => stopSpeaking(message.id), [message.id]);

  const listen = () => {
    if (reading) return stopSpeaking();
    const problem = speak(message.id, content);
    if (!problem) return;
    setMute(problem);
    window.setTimeout(() => setMute(null), 2500);
  };

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(content);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      /* clipboard can be unavailable */
    }
  };

  return (
    <div className="turn turn--assistant">
      {message.reasoning_content && <Reasoning text={message.reasoning_content} label="Thinking" />}
      {content && <Markdown onOpenPath={onOpenPath}>{content}</Markdown>}
      {content && (
        <div className={cn("turn__actions", onRegenerate && "is-pinned")}>
          <button type="button" className="ghost" onClick={() => void copy()}>
            {copied ? <Check size={13} aria-hidden /> : <Copy size={13} aria-hidden />}
            {copied ? "Copié" : "Copier"}
          </button>
          {canSpeak() && (
            <button type="button" className="ghost" onClick={listen}>
              {reading ? <Square size={13} aria-hidden /> : <Volume2 size={13} aria-hidden />}
              {mute ?? (reading ? "Arrêter la lecture" : "Lire à voix haute")}
            </button>
          )}
          {onRegenerate && (
            <button type="button" className="ghost" onClick={onRegenerate}>
              <RotateCw size={13} aria-hidden />
              Refaire la réponse
            </button>
          )}
        </div>
      )}
    </div>
  );
});
