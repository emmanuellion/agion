import { useState } from "react";
import { Brain, Check, Copy } from "lucide-react";
import type { Message } from "../types";
import { cn } from "../helpers";
import { Markdown } from "./Markdown";
import { ToolCard } from "./ToolCard";

function timeOf(timestamp: number): string {
  return new Date(timestamp).toLocaleTimeString("fr-FR", {
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function MessageView({
  message,
  onOpenPath,
}: {
  message: Message;
  onOpenPath?: (path: string) => void;
}) {
  const [copied, setCopied] = useState(false);

  if (message.role === "tool") {
    return (
      <div className="message message--tool">
        <ToolCard message={message} onOpenPath={onOpenPath} />
      </div>
    );
  }

  if (message.role === "system") {
    return null;
  }

  if (message.role === "user") {
    return (
      <div className="message message--user">
        <div className="user-bubble">{message.content}</div>
        <div className="message__time">{timeOf(message.created_at)}</div>
      </div>
    );
  }

  const content = message.content ?? "";
  const toolCalls = message.tool_calls ?? [];

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(content);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      /* clipboard unavailable */
    }
  };

  return (
    <div className="message message--assistant">
      <div className="assistant-avatar" aria-hidden="true">
        <span>A</span>
      </div>
      <div className="message__body">
        {message.reasoning_content && (
          <details className="reasoning">
            <summary>
              <Brain size={14} />
              Raisonnement
              <span className="reasoning__count">
                {message.reasoning_content.length.toLocaleString("fr-FR")} car.
              </span>
            </summary>
            <div className="reasoning__text">{message.reasoning_content}</div>
          </details>
        )}

        {content && toolCalls.length > 0 ? (
          <div className="preamble">{content}</div>
        ) : content ? (
          <Markdown onOpenPath={onOpenPath}>{content}</Markdown>
        ) : (
          toolCalls.length > 0 && <div className="muted small">Appel des outils…</div>
        )}

        {content && (
          <div className="message__actions">
            <button type="button" className="icon-button small" onClick={copy} title="Copier">
              {copied ? <Check size={14} /> : <Copy size={14} />}
              {copied ? "Copié" : "Copier"}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}

export function LiveMessage({
  content,
  reasoning,
  onOpenPath,
}: {
  content: string;
  reasoning: string;
  onOpenPath?: (path: string) => void;
}) {
  return (
    <div className="message message--assistant message--live">
      <div className="assistant-avatar is-live" aria-hidden="true">
        <span>A</span>
      </div>
      <div className="message__body">
        {reasoning && (
          <details className="reasoning" open={!content}>
            <summary>
              <Brain size={14} />
              Raisonnement en cours
            </summary>
            <div className="reasoning__text">{reasoning}</div>
          </details>
        )}
        {content ? (
          <Markdown onOpenPath={onOpenPath}>{content}</Markdown>
        ) : (
          <div className={cn("typing", reasoning && "typing--after-reasoning")}>
            <span />
            <span />
            <span />
          </div>
        )}
        <span className="caret" />
      </div>
    </div>
  );
}
