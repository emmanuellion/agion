import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage } from "../lib/api";
import type { AgentEvent, ApprovalRequest, Message, Session } from "../lib/types";
import type { PushToast } from "./useToasts";

export interface LiveTurn {
  content: string;
  reasoning: string;
}

interface Progress {
  step: number;
  maxSteps: number;
}

interface Speed {
  prefill: number | null;
  decode: number | null;
  /** Prefill timed from the first token's wait, network included. */
  estimated: boolean;
}

interface ContextUsage {
  tokens: number;
  budget: number;
}

/**
 * State of the conversation on screen and of the run in progress on it.
 * Subscribes to the agent events of the current session only.
 */
export function useAgentRun(toast: PushToast, onSettled: () => void) {
  const [session, setSession] = useState<Session | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [live, setLive] = useState<LiveTurn | null>(null);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [context, setContext] = useState<ContextUsage | null>(null);
  /** Speeds of the last run, in tokens per second. */
  const [speed, setSpeed] = useState<Speed | null>(null);
  const [activity, setActivity] = useState<string | null>(null);
  const [approval, setApproval] = useState<ApprovalRequest | null>(null);
  const [error, setError] = useState<string | null>(null);

  const sessionId = session?.id ?? null;
  const idRef = useRef<string | null>(null);
  idRef.current = sessionId;
  const settledRef = useRef(onSettled);
  settledRef.current = onSettled;

  // Tokens arrive faster than the screen refreshes: paint once per frame.
  const pending = useRef<LiveTurn>({ content: "", reasoning: "" });
  const frame = useRef(0);
  const flush = useCallback(() => {
    frame.current = 0;
    const chunk = pending.current;
    pending.current = { content: "", reasoning: "" };
    setLive((previous) => ({
      content: (previous?.content ?? "") + chunk.content,
      reasoning: (previous?.reasoning ?? "") + chunk.reasoning,
    }));
  }, []);
  const clearLive = useCallback(() => {
    cancelAnimationFrame(frame.current);
    frame.current = 0;
    pending.current = { content: "", reasoning: "" };
    setLive(null);
  }, []);

  const idle = useCallback(() => {
    setRunning(false);
    clearLive();
    setActivity(null);
    setProgress(null);
    setApproval(null);
  }, [clearLive]);

  const show = useCallback(
    (next: Session) => {
      setSession(next);
      setMessages(next.messages);
      setContext(null);
      setSpeed(null);
      setError(null);
      idle();
    },
    [idle],
  );

  useEffect(() => {
    const handle = (event: AgentEvent) => {
      if (event.session_id !== idRef.current) return;
      switch (event.type) {
        case "run_started":
          setRunning(true);
          clearLive();
          setMessages(event.messages);
          break;
        case "step":
          setProgress({ step: event.step, maxSteps: event.max_steps });
          break;
        case "delta":
          if (event.kind === "tool_call") {
            setActivity(`Prépare l'appel ${event.text}`);
            break;
          }
          pending.current[event.kind] += event.text;
          if (!frame.current) frame.current = requestAnimationFrame(flush);
          break;
        case "message":
          setMessages((previous) =>
            previous.some((message) => message.id === event.message.id)
              ? previous
              : [...previous, event.message],
          );
          if (event.message.role === "assistant") clearLive();
          if (event.message.role === "tool") setActivity(null);
          break;
        case "tool_started":
          setActivity(event.summary);
          break;
        case "activity":
          setActivity(event.text);
          break;
        case "approval_request":
          setApproval(event);
          break;
        case "approval_resolved":
          setApproval((previous) => (previous?.call_id === event.call_id ? null : previous));
          break;
        case "context":
          setContext({ tokens: event.tokens, budget: event.budget });
          break;
        case "context_compacted":
          setContext({ tokens: event.tokens, budget: event.budget });
          toast("info", `Contexte compacté : ${event.summarized_messages} messages résumés.`);
          break;
        case "context_trimmed":
          toast(
            "warning",
            `Contexte plein : ${event.dropped} anciens messages ou résultats ne sont plus envoyés au modèle.`,
          );
          break;
        case "run_finished":
          idle();
          setSpeed({
            prefill: event.prefill_tokens_per_second,
            decode: event.tokens_per_second,
            estimated: event.prefill_estimated,
          });
          void api
            .getSession(event.session_id)
            .then((fresh) => {
              if (idRef.current !== fresh.id) return;
              setSession(fresh);
              setMessages(fresh.messages);
            })
            .catch(() => undefined);
          settledRef.current();
          break;
        case "warning":
          toast("error", event.message);
          break;
        case "error":
          idle();
          if (event.message.toLowerCase().includes("annulée")) toast("info", event.message);
          else setError(event.message);
          settledRef.current();
          break;
      }
    };

    const subscription = listen<AgentEvent>("agion://agent", (event) => handle(event.payload));
    return () => {
      void subscription.then((unlisten) => unlisten());
      cancelAnimationFrame(frame.current);
    };
  }, [toast, flush, clearLive, idle]);

  /** Starts a run. False when the backend refused it: nothing was sent. */
  const start = useCallback(
    async (request: (id: string) => Promise<void>): Promise<boolean> => {
      if (!sessionId || running) return false;
      setRunning(true);
      setError(null);
      try {
        await request(sessionId);
        return true;
      } catch (cause) {
        setRunning(false);
        // A toast, not the run error box: its "Relancer" would regenerate
        // the previous answer, since this message never reached the history.
        toast("error", errorMessage(cause));
        return false;
      }
    },
    [sessionId, running, toast],
  );

  const send = useCallback(
    (text: string) => start((id) => api.sendMessage(id, text)),
    [start],
  );
  const regenerate = useCallback(() => start(api.regenerate), [start]);

  const stop = useCallback(async () => {
    if (!sessionId) return;
    try {
      await api.cancelRun(sessionId);
    } catch (cause) {
      toast("info", errorMessage(cause));
    }
  }, [sessionId, toast]);

  const decide = useCallback(
    async (allow: boolean) => {
      if (!approval) return;
      setApproval(null);
      try {
        await api.resolveApproval(approval.call_id, allow);
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [approval, toast],
  );

  return {
    session,
    setSession,
    messages,
    live,
    running,
    progress,
    context,
    speed,
    activity,
    approval,
    error,
    setError,
    show,
    send,
    regenerate,
    stop,
    decide,
  };
}
