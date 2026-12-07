import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage } from "../lib/api";
import type { AgentEvent, ApprovalRequest, Attachment, Message, Session } from "../lib/types";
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

/** Where a conversation's run stands, shown as a dot in the list. */
export interface RunMark {
  state: "running" | "done" | "failed";
  /** A step waiting for the user's decision. */
  approval?: ApprovalRequest;
  /** Why a run failed while its conversation was not shown. */
  message?: string;
}

/**
 * State of the conversation on screen and of the run in progress on it.
 * Runs go on when another conversation is shown: `runs` tracks every one, and
 * their streamed text is kept so it is back when their conversation is.
 */
export function useAgentRun(toast: PushToast, onSettled: () => void) {
  const [session, setSession] = useState<Session | null>(null);
  const [messages, setMessages] = useState<Message[]>([]);
  const [live, setLive] = useState<LiveTurn | null>(null);
  const [runs, setRuns] = useState<Record<string, RunMark>>({});
  const runsRef = useRef(runs);
  runsRef.current = runs;
  const [progress, setProgress] = useState<Progress | null>(null);
  const [context, setContext] = useState<ContextUsage | null>(null);
  /** Speeds of the last run, in tokens per second. */
  const [speed, setSpeed] = useState<Speed | null>(null);
  const [activity, setActivity] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  const sessionId = session?.id ?? null;
  const idRef = useRef<string | null>(null);
  idRef.current = sessionId;
  const settledRef = useRef(onSettled);
  settledRef.current = onSettled;

  const mark = sessionId ? runs[sessionId] : undefined;
  const running = mark?.state === "running";
  const approval = mark?.approval ?? null;

  const setMark = useCallback((id: string, next: RunMark | null) => {
    setRuns((previous) => {
      const { [id]: _old, ...rest } = previous;
      return next ? { ...rest, [id]: next } : rest;
    });
  }, []);

  // Text of the answer being written, per conversation.
  const buffers = useRef<Record<string, LiveTurn>>({});
  // Tokens arrive faster than the screen refreshes: paint once per frame.
  const frame = useRef(0);
  const flush = useCallback(() => {
    frame.current = 0;
    const buffer = idRef.current ? buffers.current[idRef.current] : undefined;
    setLive(buffer ? { ...buffer } : null);
  }, []);
  const clearLive = useCallback((id: string) => {
    delete buffers.current[id];
    if (id !== idRef.current) return;
    cancelAnimationFrame(frame.current);
    frame.current = 0;
    setLive(null);
  }, []);

  const idle = useCallback(() => {
    setActivity(null);
    setProgress(null);
  }, []);

  const show = useCallback(
    (next: Session) => {
      cancelAnimationFrame(frame.current);
      frame.current = 0;
      idRef.current = next.id;
      setSession(next);
      setMessages(next.messages);
      const buffer = buffers.current[next.id];
      setLive(buffer ? { ...buffer } : null);
      setContext(null);
      setSpeed(null);
      const seen = runsRef.current[next.id];
      setError(seen?.state === "failed" ? (seen.message ?? null) : null);
      idle();
      // Seen: a finished run no longer needs its dot.
      setRuns((previous) => {
        if (!previous[next.id] || previous[next.id].state === "running") return previous;
        const { [next.id]: _seen, ...rest } = previous;
        return rest;
      });
    },
    [idle],
  );

  useEffect(() => {
    /** Updates the dot of the event's conversation, shown or not. */
    const track = (event: AgentEvent) => {
      const id = event.session_id;
      const shown = id === idRef.current;
      switch (event.type) {
        case "run_started":
          setMark(id, { state: "running" });
          clearLive(id);
          break;
        case "delta":
          if (event.kind === "tool_call") break;
          buffers.current[id] ??= { content: "", reasoning: "" };
          buffers.current[id][event.kind] += event.text;
          if (shown && !frame.current) frame.current = requestAnimationFrame(flush);
          break;
        case "message":
          if (event.message.role === "assistant") clearLive(id);
          break;
        case "approval_request":
          setRuns((previous) => ({ ...previous, [id]: { state: "running", approval: event } }));
          break;
        case "approval_resolved":
          setRuns((previous) => {
            const current = previous[id];
            if (current?.approval?.call_id !== event.call_id) return previous;
            return { ...previous, [id]: { state: current.state } };
          });
          break;
        case "run_finished":
          clearLive(id);
          // The backend sends `error` then `run_finished` for a truncated end: stay failed.
          setRuns((previous) => {
            const { [id]: old, ...rest } = previous;
            if (shown) return rest;
            return old?.state === "failed" ? previous : { ...rest, [id]: { state: "done" } };
          });
          settledRef.current();
          break;
        case "error": {
          clearLive(id);
          setMark(
            id,
            shown || event.cancelled ? null : { state: "failed", message: event.message },
          );
          settledRef.current();
          break;
        }
      }
    };

    const handle = (event: AgentEvent) => {
      track(event);
      if (event.session_id !== idRef.current) return;
      switch (event.type) {
        case "run_started":
          setMessages(event.messages);
          break;
        case "step":
          setProgress({ step: event.step, maxSteps: event.max_steps });
          break;
        case "delta":
          if (event.kind === "tool_call") setActivity(`Prépare l'appel ${event.text}`);
          break;
        case "message":
          setMessages((previous) =>
            previous.some((message) => message.id === event.message.id)
              ? previous
              : [...previous, event.message],
          );
          if (event.message.role === "tool") setActivity(null);
          break;
        case "tool_started":
          setActivity(event.summary);
          break;
        case "activity":
          setActivity(event.text);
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
          break;
        case "warning":
          toast("error", event.message);
          break;
        case "error":
          idle();
          if (event.cancelled) toast("info", event.message);
          else setError(event.message);
          break;
      }
    };

    const subscription = listen<AgentEvent>("agion://agent", (event) => handle(event.payload));
    return () => {
      void subscription.then((unlisten) => unlisten());
      cancelAnimationFrame(frame.current);
    };
  }, [toast, flush, clearLive, idle, setMark]);

  /** Starts a run. False when the backend refused it: nothing was sent. */
  const start = useCallback(
    async (request: (id: string) => Promise<void>): Promise<boolean> => {
      if (!sessionId || running) return false;
      setMark(sessionId, { state: "running" });
      setError(null);
      try {
        await request(sessionId);
        return true;
      } catch (cause) {
        setMark(sessionId, null);
        // A toast, not the run error box: its "Relancer" would regenerate
        // the previous answer, since this message never reached the history.
        toast("error", errorMessage(cause));
        return false;
      }
    },
    [sessionId, running, toast, setMark],
  );

  const send = useCallback(
    (text: string, attachments: Attachment[] = []) =>
      start((id) => api.sendMessage(id, text, attachments)),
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

  /** Allows or refuses, or answers with the value of a server's choice. */
  const decide = useCallback(
    async (decision: boolean | string) => {
      if (!approval) return;
      const id = approval.session_id;
      setRuns((previous) =>
        previous[id] ? { ...previous, [id]: { state: previous[id].state } } : previous,
      );
      try {
        const choice = typeof decision === "string" ? decision : undefined;
        await api.resolveApproval(approval.call_id, decision !== false, choice);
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
    runs,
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
