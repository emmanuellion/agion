import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowDown, Check, Copy, FileText, Image as ImageIcon, RotateCw } from "lucide-react";
import type { Message } from "../../lib/types";
import type { LiveTurn } from "../../hooks/useAgentRun";
import { cn, formatTime } from "../../lib/format";
import { Markdown } from "./Markdown";
import { ToolGroup } from "./ToolRow";

type Block =
  | { kind: "user" | "assistant"; key: string; message: Message }
  | { kind: "tools"; key: string; messages: Message[] };

/** Consecutive tool results are shown as one group under the turn that called them. */
function toBlocks(messages: Message[]): Block[] {
  const blocks: Block[] = [];
  for (const message of messages) {
    if (message.role === "tool") {
      const last = blocks[blocks.length - 1];
      if (last?.kind === "tools") last.messages.push(message);
      else blocks.push({ kind: "tools", key: message.id, messages: [message] });
    } else if (message.role === "user") {
      blocks.push({ kind: "user", key: message.id, message });
    } else if (message.role === "assistant" && (message.content || message.reasoning_content)) {
      blocks.push({ kind: "assistant", key: message.id, message });
    }
  }
  return blocks;
}

interface Props {
  sessionId: string | null;
  messages: Message[];
  live: LiveTurn | null;
  running: boolean;
  activity: string | null;
  error: string | null;
  empty: React.ReactNode;
  onOpenPath: (path: string) => void;
  onRegenerate: () => void;
  onDismissError: () => void;
}

export function Thread({
  sessionId,
  messages,
  live,
  running,
  activity,
  error,
  empty,
  onOpenPath,
  onRegenerate,
  onDismissError,
}: Props) {
  const scroller = useRef<HTMLDivElement>(null);
  const [pinned, setPinned] = useState(true);
  const blocks = useMemo(() => toBlocks(messages), [messages]);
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
  }, [pinned, messages, live, activity, error]);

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
    return () => observer.disconnect();
  }, []);

  const waiting =
    activity ?? (live?.content ? null : live?.reasoning ? "Réfléchit" : "Attend le modèle");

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

        {blocks.map((block, index) => {
          if (block.kind === "tools") {
            return (
              <ToolGroup
                key={block.key}
                messages={block.messages}
                live={running && index === blocks.length - 1}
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
                            <ImageIcon size={14} aria-hidden />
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
              <Reasoning text={live.reasoning} open={!live.content} label="Réflexion en cours" />
            )}
            {live?.content && <Markdown onOpenPath={onOpenPath}>{live.content}</Markdown>}
            {waiting && (
              <div className="activity">
                <span className="spinner" aria-hidden />
                <span className="activity__text">{waiting}</span>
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

function Reasoning({ text, open, label }: { text: string; open?: boolean; label: string }) {
  return (
    <details className="reasoning" open={open}>
      <summary>{label}</summary>
      <div className="reasoning__text">{text}</div>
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
  const content = message.content ?? "";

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
      {message.reasoning_content && (
        <Reasoning text={message.reasoning_content} label="Réflexion" />
      )}
      {content && <Markdown onOpenPath={onOpenPath}>{content}</Markdown>}
      {content && (
        <div className={cn("turn__actions", onRegenerate && "is-pinned")}>
          <button type="button" className="ghost" onClick={() => void copy()}>
            {copied ? <Check size={13} aria-hidden /> : <Copy size={13} aria-hidden />}
            {copied ? "Copié" : "Copier"}
          </button>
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
