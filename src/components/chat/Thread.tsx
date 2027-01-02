import {
  Fragment,
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type WheelEvent,
} from "react";
import {
  ArrowDown,
  Check,
  Copy,
  FileText,
  GitBranch,
  History,
  MessageSquareQuote,
  Quote as QuoteIcon,
  Image as ImageIcon,
  RotateCw,
  SquareSlash,
  Square,
  Volume2,
} from "lucide-react";
import type { Message, Quote } from "../../lib/types";
import { useLive, type LiveFeed, type LiveTurn } from "../../lib/liveFeed";
import { quoteOf, selectedIn } from "../../lib/quotes";
import { useCopy } from "../../hooks/useCopy";
import { cn, formatMoment, plain } from "../../lib/format";
import { findRanges, highlight } from "../../lib/find";
import type { VoiceNeed } from "../../lib/voiceNeeds";
import { canSpeak, lacksVoice, speak, stopSpeaking, useSpeaking } from "../../lib/speech";
import { FindBar } from "./FindBar";
import { Markdown } from "./Markdown";
import { showPicture } from "./Lightbox";
import { ImageThumb } from "./Media";
import { Quotes } from "./Quotes";
import { Proofs } from "./Proofs";
import { workOf, type Undo, type Work } from "../../lib/work";
import { agentOf, inBackground, isAgentCall, toldByAgion, type SubAgent } from "../../lib/agents";
import { crossingOf, type Crossing } from "../../lib/exchange";
import { Exchange } from "./Exchange";
import { AgentFleet } from "./AgentFleet";
import { ToolGroup } from "./ToolRow";
import { WorkCard } from "./WorkCard";

/** What the user wrote, with the `/skill` it called in colour. */
function Said({ text, call }: { text: string; call?: [number, number] }) {
  if (!call) return <>{text}</>;
  return (
    <>
      {text.slice(0, call[0])}
      <span className="bubble__call">{text.slice(...call)}</span>
      {text.slice(call[1])}
    </>
  );
}

type Block =
  | { kind: "user" | "assistant"; key: string; message: Message }
  | { kind: "tools"; key: string; messages: Message[]; told?: boolean }
  | { kind: "exchange"; key: string; crossings: Crossing[] }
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
    const crossing = crossingOf(message);
    if (crossing) {
      const last = blocks[blocks.length - 1];
      if (last?.kind === "exchange") last.crossings.push(crossing);
      else blocks.push({ kind: "exchange", key: message.id, crossings: [crossing] });
      continue;
    }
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
  live: LiveFeed;
  /** Sub-agents at work. */
  agents?: SubAgent[];
  running: boolean;
  /** The run waits for the user's approval. */
  waiting?: boolean;
  activity: string | null;
  /** The message being sent to another conversation, whose answer is waited for. */
  calling?: Message | null;
  /** The title of another conversation, when it still exists. */
  titleOf?: (id: string) => string | undefined;
  onOpenSession?: (id: string) => void;
  error: string | null;
  empty: React.ReactNode;
  /** Shown among the messages, at the time it was asked for. The model never sees it. */
  note?: { at: number; content: React.ReactNode } | null;
  /** What is searched for in the conversation, while the search is open. */
  find?: { query: string; asked: number } | null;
  onFind?: (query: string | null) => void;
  /** Changes when files may have changed. */
  revision?: number;
  onOpenPath: (path: string) => void;
  /** No voice of this computer can read an answer. */
  onVoiceNeed?: (need: VoiceNeed) => void;
  onShowPage?: (page: string) => void;
  onUndo?: (undo: Undo) => void;
  /** Goes back to just before this message of the user. */
  onRewind?: (message: Message) => void;
  /** Opens a copy of what came before this message, with its text to change. */
  onBranch?: (message: Message) => void;
  /** Refers to a message, or to the passage selected in it, in the next one. */
  onQuote?: (quote: Quote) => void;
  /** The same, in another conversation the user chooses. */
  onQuoteElsewhere?: (quote: Quote) => void;
  /** Goes to what a passage of another conversation comes from. */
  onOpenQuote?: (quote: Quote) => void;
  /** The message to show once its conversation is on screen. */
  arriving?: { session: string; message: string } | null;
  onArrived?: () => void;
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
  calling = null,
  titleOf,
  onOpenSession,
  error,
  empty,
  note = null,
  find = null,
  onFind = () => {},
  revision = 0,
  onOpenPath,
  onVoiceNeed,
  onShowPage = () => {},
  onUndo = () => {},
  onRewind,
  onBranch,
  onQuote,
  onQuoteElsewhere,
  onOpenQuote,
  arriving = null,
  onArrived,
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
    return toBlocks(running && calling ? [...kept, calling] : kept, running, noted);
  }, [messages, running, apart, noted, calling]);
  const blocks = withLive(stored, messages, agents);
  // Only the end is drawn. The start holds still while the user reads higher up,
  // and catches up once they are back at the end.
  const latest = Math.max(0, blocks.length - PAGE);
  const [from, setFrom] = useState({ sessionId, at: latest });
  /** Where each conversation was left, when it was not at its end. */
  const places = useRef(new Map<string, { at: number; top: number }>());
  if (from.sessionId !== sessionId) {
    const place = places.current.get(sessionId ?? "");
    setFrom({ sessionId, at: Math.min(place?.at ?? latest, latest) });
    setPinned(!place);
  } else if (from.at > latest || (pinned && !find && latest - from.at > PAGE)) {
    setFrom({ sessionId, at: latest });
  }
  /** Where the thread was last seen: a scroll is told up or down from it. */
  const lastTop = useRef(0);
  /** The end of the thread at that time. */
  const lastEnd = useRef(0);
  /** Moves the thread for the app: this scroll is not taken for one of the user. */
  const moveTo = (el: HTMLElement, top: number) => {
    el.scrollTop = top;
    lastTop.current = el.scrollTop;
    lastEnd.current = el.scrollHeight - el.clientHeight;
  };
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
    if (el && fromEnd.current !== null) moveTo(el, el.scrollHeight - fromEnd.current);
    fromEnd.current = null;
  }, [from]);
  // The conversation seen at work: only its card comes in with a movement.
  const watched = useRef<string | null>(null);
  useEffect(() => {
    if (running) watched.current = sessionId;
    else if (watched.current !== sessionId) watched.current = null;
  }, [running, sessionId]);
  const lastAssistant = [...blocks].reverse().find((block) => block.kind === "assistant")?.key;
  // A request can stay without its answer long after its error box is gone: hidden,
  // stopped, or lost with the window. Read from the messages, so it can always be asked again.
  const last = messages[messages.length - 1];
  const answered = last?.role === "assistant" && Boolean(last.content) && !last.tool_calls?.length;
  const unanswered = Boolean(last) && !answered && !running && !error;
  /** The message to send again; undefined when the agent had started to work on it. */
  const unsent = unanswered && last.role === "user" && !toldByAgion(last) ? last.id : undefined;

  const toBottom = () => {
    const el = scroller.current;
    if (el) moveTo(el, el.scrollHeight);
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
      setPinned(true);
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
      else setPinned(true);
    };
    glide.current = requestAnimationFrame(frame);
  };
  useEffect(() => stopGlide, []);

  // A conversation opens where it was left, else at its end.
  const drawn = useRef(sessionId);
  useLayoutEffect(() => {
    stopGlide();
    drawn.current = sessionId;
    const place = places.current.get(sessionId ?? "");
    if (place && scroller.current) moveTo(scroller.current, place.top);
  }, [sessionId]);

  useLayoutEffect(() => {
    if (pinned) toBottom();
  }, [pinned, messages, agents, activity, error]);

  // What came in below while the user reads higher up.
  const written = messages.length + (useLive(live, sessionId, hasText) ? 1 : 0);
  const [read, setRead] = useState({ sessionId, written });
  if (read.sessionId !== sessionId || (pinned && read.written !== written)) {
    setRead({ sessionId, written });
  }
  const news = !pinned && written > read.written;

  // Search: each passage that holds the words, and the one shown.
  const words = find?.query.trim() ?? "";
  const found = useMemo(() => {
    const wanted = plain(words);
    if (!wanted) return [];
    return blocks.flatMap((block) => {
      if (block.kind !== "user" && block.kind !== "assistant") return [];
      const count = plain(block.message.content ?? "").split(wanted).length - 1;
      return Array.from({ length: count }, (_, nth) => ({ key: block.key, nth }));
    });
    // The blocks are made again at each render; they follow the messages.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [words, stored]);
  const [seen, setSeen] = useState<{ key: string; nth: number } | null>(null);
  const seenAt = found.findIndex(({ key, nth }) => key === seen?.key && nth === seen.nth);
  const foundAt = Math.max(0, seenAt);
  const target = found[foundAt]?.key ?? null;
  const nth = found[foundAt]?.nth ?? 0;
  const step = (by: number) => {
    if (found.length > 0) setSeen(found[(foundAt + by + found.length) % found.length]);
  };
  const targetAt = target ? blocks.findIndex((block) => block.key === target) : -1;
  if (targetAt !== -1 && targetAt < from.at) setFrom({ sessionId, at: targetAt });
  const asked = find?.asked;
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el || !target) return;
    const turn = el.querySelector(`[data-message="${CSS.escape(target)}"]`);
    if (!turn) return;
    stopGlide();
    setPinned(false);
    const place = (findRanges(turn, words)[nth] ?? turn).getBoundingClientRect();
    moveTo(el, el.scrollTop + place.top - el.getBoundingClientRect().top - el.clientHeight / 3);
  }, [target, nth, words, asked]);
  // Going to a message that was quoted: it is drawn first when it is further up.
  const [going, setGoing] = useState<{ key: string } | null>(null);
  const goTo = (id: string) => {
    const at = blocks.findIndex((block) => block.key === id);
    if (at === -1) return;
    stopGlide();
    setPinned(false);
    if (at < from.at) setFrom({ sessionId, at });
    setGoing({ key: id });
  };
  useLayoutEffect(() => {
    const el = scroller.current;
    const turn = going && el?.querySelector(`[data-message="${CSS.escape(going.key)}"]`);
    if (!el || !turn) return;
    const top = turn.getBoundingClientRect().top - el.getBoundingClientRect().top;
    moveTo(el, el.scrollTop + top - el.clientHeight / 6);
    turn.classList.add("is-found");
    const timer = window.setTimeout(() => turn.classList.remove("is-found"), 1600);
    return () => {
      window.clearTimeout(timer);
      turn.classList.remove("is-found");
    };
  }, [going]);
  // Coming from a quote in another conversation.
  useEffect(() => {
    if (!arriving || arriving.session !== sessionId) return;
    goTo(arriving.message);
    onArrived?.();
    // Once per arrival: the messages came with the conversation.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [arriving, sessionId]);
  const elsewhere = (quote: Quote) =>
    quote.session && quote.session.id !== sessionId ? quote.session.id : null;
  // Always the same function: finished answers are not drawn again for it.
  const quoteRef = useRef(onQuote);
  quoteRef.current = onQuote;
  const quote = useCallback((quote: Quote) => quoteRef.current?.(quote), []);
  const quoteElsewhereRef = useRef(onQuoteElsewhere);
  quoteElsewhereRef.current = onQuoteElsewhere;
  const quoteElsewhere = useCallback((quote: Quote) => quoteElsewhereRef.current?.(quote), []);

  // The passages on screen are marked again when what is drawn changes.
  useEffect(() => {
    const el = scroller.current;
    if (!el || !words) return;
    const ranges = [...el.querySelectorAll("[data-message]")].map((turn) => ({
      id: turn.getAttribute("data-message"),
      ranges: findRanges(turn, words),
    }));
    highlight(
      ranges.flatMap((turn) => turn.ranges),
      ranges.find((turn) => turn.id === target)?.ranges[nth] ?? null,
    );
    return () => highlight([], null);
  }, [words, target, nth, stored, from]);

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
    let height = el.clientHeight;
    const observer = new ResizeObserver(() => {
      // The message box grew: what is read goes up with it, and comes back down with it.
      const lost = height - el.clientHeight;
      height = el.clientHeight;
      if (pinnedRef.current) toBottom();
      else if (lost) moveTo(el, el.scrollTop + lost);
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
      onWheel={(event) => {
        stopGlide();
        // Before the scroll itself: text coming in meanwhile would undo it.
        if (pinned && leavesEnd(event)) {
          pinnedRef.current = false;
          setPinned(false);
        }
      }}
      onTouchStart={stopGlide}
      onKeyDown={stopGlide}
      onScroll={(event) => {
        const el = event.currentTarget;
        const moved = el.scrollTop - lastTop.current;
        lastTop.current = el.scrollTop;
        const end = el.scrollHeight - el.clientHeight;
        const resized = end !== lastEnd.current;
        lastEnd.current = end;
        const left = end - el.scrollTop;
        // Sending a message makes the thread shorter, then longer: it moves up without
        // the user, and must still follow the answer.
        if (pinned && moved < 0 && left > 1 && resized) return toBottom();
        // Any move up leaves the end, however small; only a move down comes back to it.
        // Text made shorter by a change of size moves it up too, but leaves it at the end.
        const atEnd = pinned ? moved >= 0 || left <= 1 : moved > 0 && left < 24;
        // Only a real change: React keeps a repeated value aside and plays it again over
        // the one set when the conversation changes, which lost the place left.
        if (atEnd !== pinned) setPinned(atEnd);
        if (!sessionId || drawn.current !== sessionId) return;
        if (atEnd) places.current.delete(sessionId);
        else places.current.set(sessionId, { at: from.at, top: el.scrollTop });
      }}
    >
      {find && (
        <FindBar
          query={find.query}
          asked={find.asked}
          onQuery={onFind}
          at={foundAt}
          count={found.length}
          onStep={step}
          onClose={() => onFind(null)}
        />
      )}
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
          if (block.kind === "exchange") {
            return (
              <Exchange
                key={block.key}
                crossings={block.crossings}
                titleOf={titleOf}
                onOpen={onOpenSession}
                onOpenPath={onOpenPath}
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
              <div className="turn turn--user" key={block.key} data-message={block.key}>
                {files.length > 0 && (
                  <ul className="attachments attachments--sent" aria-label="Pièces jointes">
                    {files.map((file) => (
                      <li key={file.path}>
                        <button
                          type="button"
                          className="attachment"
                          onClick={() =>
                            file.image
                              ? showPicture({ path: file.path, sessionId, name: file.name })
                              : onOpenPath(file.path)
                          }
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
                <Quotes
                  quotes={block.message.meta?.quotes ?? []}
                  reachable={(quote) => {
                    const other = elsewhere(quote);
                    return other
                      ? titleOf?.(other) !== undefined
                      : blocks.some((block) => block.key === quote.id);
                  }}
                  onOpen={(quote) => (elsewhere(quote) ? onOpenQuote?.(quote) : goTo(quote.id))}
                />
                {block.message.content && (
                  <div className="bubble">
                    <Said text={block.message.content} call={block.message.meta?.skill_call} />
                  </div>
                )}
                {block.message.meta?.skill_name && (
                  <p className="turn__skill">
                    <SquareSlash size={13} aria-hidden />
                    Skill « {block.message.meta.skill_name} » transmis à l'agent
                  </p>
                )}
                <div className={cn("turn__actions", block.message.id === unsent && "is-pinned")}>
                  <Moment at={block.message.created_at} />
                  {block.message.id === unsent && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={onRegenerate}
                      title="Renvoyer ce message, resté sans réponse"
                    >
                      <RotateCw size={13} aria-hidden />
                      Renvoyer
                    </button>
                  )}
                  {block.message.content && <CopyText text={block.message.content} />}
                  {block.message.content && onQuote && (
                    <QuoteButton message={block.message} onQuote={quote} />
                  )}
                  {block.message.content && onQuoteElsewhere && (
                    <QuoteButton message={block.message} onQuote={quoteElsewhere} elsewhere />
                  )}
                  {onRewind && !running && (
                    <button
                      type="button"
                      className="ghost"
                      onClick={() => onRewind(block.message)}
                      title="Remettre la conversation et les fichiers comme avant ce message"
                    >
                      <History size={13} aria-hidden />
                      Revenir ici
                    </button>
                  )}
                  {onBranch && onRewind && !running && (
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
              </div>
            );
          }
          return (
            <AssistantTurn
              key={block.key}
              message={block.message}
              onOpenPath={onOpenPath}
              onVoiceNeed={onVoiceNeed}
              onQuote={onQuote && quote}
              onQuoteElsewhere={onQuoteElsewhere && quoteElsewhere}
              onRegenerate={
                block.key === lastAssistant && answered && !running ? onRegenerate : undefined
              }
            />
          );
        })}

        {running && (
          <div className="turn turn--assistant" aria-live="polite">
            <LiveAnswer
              feed={live}
              sessionId={sessionId}
              onOpenPath={onOpenPath}
              onGrow={() => {
                if (pinnedRef.current) toBottom();
              }}
            />
            {/* Under its text too: it may be done, and a long file on its way.
                The sub-agents say what they do themselves. */}
            {agents.length === 0 && (
              <div className="activity">
                <span className="spinner" role="img" aria-label="L'agent travaille" />
                {activity ? <span className="activity__text">{activity}</span> : <WaitingWords />}
              </div>
            )}
          </div>
        )}

        {unanswered && !unsent && (
          <button
            type="button"
            className="button button--small thread__again"
            onClick={onRegenerate}
            title="Le travail s'est arrêté avant la réponse : le reprendre où il en est"
          >
            <RotateCw size={13} aria-hidden />
            Relancer
          </button>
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
        {news ? "Nouveau message" : "Derniers messages"}
      </button>
    </div>
  );
}

/** Whether this turn of the wheel moves the thread up, and not a box inside it. */
function leavesEnd({ currentTarget, target, deltaX, deltaY, ctrlKey }: WheelEvent<HTMLElement>) {
  if (ctrlKey || deltaY >= 0 || Math.abs(deltaX) > -deltaY || currentTarget.scrollTop <= 0) {
    return false;
  }
  let at = target instanceof Element ? target : null;
  while (at && at !== currentTarget) {
    if (at.scrollTop > 0) return false;
    at = at.parentElement;
  }
  return true;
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

/** What shows while the agent works without saying on what: another word every few seconds. */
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

const hasText = (turn: LiveTurn | null) => Boolean(turn?.content);
const whole = (turn: LiveTurn | null) => turn;

/** The answer being written: the only part of the thread drawn again at each frame. */
function LiveAnswer({
  feed,
  sessionId,
  onOpenPath,
  onGrow,
}: {
  feed: LiveFeed;
  sessionId: string | null;
  onOpenPath: (path: string) => void;
  /** Its text changed. */
  onGrow: () => void;
}) {
  const live = useLive(feed, sessionId, whole);
  const growRef = useRef(onGrow);
  growRef.current = onGrow;
  useLayoutEffect(() => growRef.current(), [live]);
  return (
    <>
      {live?.reasoning && (
        <Reasoning text={live.reasoning} open={!live.content} label="Thinking en cours" />
      )}
      {live?.content && (
        <Markdown onOpenPath={onOpenPath} live>
          {live.content}
        </Markdown>
      )}
    </>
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

/** When a message was written; its date in full on hover. */
function Moment({ at }: { at: number }) {
  return (
    <time
      className="turn__time"
      dateTime={new Date(at).toISOString()}
      title={formatMoment(at, true)}
    >
      {formatMoment(at)}
    </time>
  );
}

function CopyText({ text }: { text: string }) {
  const { copied, failed, copy } = useCopy(text);
  return (
    <button type="button" className="ghost" onClick={() => void copy()}>
      {copied ? <Check size={13} aria-hidden /> : <Copy size={13} aria-hidden />}
      {copied ? "Copié" : failed ? "Copie impossible" : "Copier"}
    </button>
  );
}

function QuoteButton({
  message,
  onQuote,
  elsewhere = false,
}: {
  message: Message;
  onQuote: (quote: Quote) => void;
  /** In another conversation, chosen next. */
  elsewhere?: boolean;
}) {
  return (
    <button
      type="button"
      className="ghost"
      // The press must not undo the selection it is about.
      onMouseDown={(event) => event.preventDefault()}
      onClick={(event) => {
        const turn = event.currentTarget.closest("[data-message]");
        onQuote(quoteOf(message, selectedIn(turn)));
      }}
      title={
        elsewhere
          ? "Citer dans une autre conversation ce message, ou seulement le passage sélectionné"
          : "Citer ce message dans le prochain, ou seulement le passage sélectionné"
      }
    >
      {elsewhere ? (
        <MessageSquareQuote size={13} aria-hidden />
      ) : (
        <QuoteIcon size={13} aria-hidden />
      )}
      {elsewhere ? "Citer ailleurs" : "Citer"}
    </button>
  );
}

// Memoised so a streamed token does not re-parse the Markdown of finished answers.
const AssistantTurn = memo(function AssistantTurn({
  message,
  onOpenPath,
  onVoiceNeed,
  onQuote,
  onQuoteElsewhere,
  onRegenerate,
}: {
  message: Message;
  onOpenPath: (path: string) => void;
  onVoiceNeed?: (need: VoiceNeed) => void;
  onQuote?: (quote: Quote) => void;
  onQuoteElsewhere?: (quote: Quote) => void;
  onRegenerate?: () => void;
}) {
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
    if (onVoiceNeed && lacksVoice(problem)) return onVoiceNeed("voice");
    setMute(problem);
    window.setTimeout(() => setMute(null), 2500);
  };

  return (
    <div className="turn turn--assistant" data-message={message.id}>
      {message.reasoning_content && <Reasoning text={message.reasoning_content} label="Thinking" />}
      {content && <Markdown onOpenPath={onOpenPath}>{content}</Markdown>}
      {message.meta?.proofs && <Proofs proofs={message.meta.proofs} />}
      {content && (
        <div className={cn("turn__actions", onRegenerate && "is-pinned")}>
          <CopyText text={content} />
          {onQuote && <QuoteButton message={message} onQuote={onQuote} />}
          {onQuoteElsewhere && (
            <QuoteButton message={message} onQuote={onQuoteElsewhere} elsewhere />
          )}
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
          <Moment at={message.created_at} />
        </div>
      )}
    </div>
  );
});
