import { useCallback, useEffect, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { api, errorMessage } from "../lib/api";
import type {
  AgentEvent,
  ApprovalRequest,
  Attachment,
  Compacted,
  Config,
  Message,
  Session,
  Quote,
} from "../lib/types";
import { follow, toldByAgion, type SubAgent } from "../lib/agents";
import { told } from "../lib/i18n";
import { createLiveFeed, type LiveTurn } from "../lib/liveFeed";
import type { PushToast } from "./useToasts";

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
  /** Asked meanwhile by other sub-agents: shown one after the other. */
  later?: ApprovalRequest[];
}

/** `mark` without the request `callId`, answered or expired: the next one shows. */
function answered(mark: RunMark, callId: string): RunMark {
  const [approval, ...later] = [mark.approval, ...(mark.later ?? [])].filter(
    (request) => request && request.call_id !== callId,
  ) as ApprovalRequest[];
  return approval ? { ...mark, approval, later } : { state: mark.state };
}

/** A message written while the conversation generates. */
export interface QueuedMessage {
  id: string;
  text: string;
  attachments: Attachment[];
  quotes: Quote[];
}

/** What the screen shows of one conversation. */
interface View {
  session: Session | null;
  messages: Message[];
  /** Sub-agents whose result is not in the messages yet. */
  agents: SubAgent[];
  progress: Progress | null;
  context: ContextUsage | null;
  /** Speeds of the last run, in tokens per second. */
  speed: Speed | null;
  activity: string | null;
  /** The message being sent to another conversation: shown while its answer is waited for. */
  calling: Message | null;
}

const NOTHING: View = {
  session: null,
  messages: [],
  agents: [],
  progress: null,
  context: null,
  speed: null,
  activity: null,
  calling: null,
};
const IDLE = { activity: null, calling: null, progress: null };

/**
 * State of the conversations on screen, one or two side by side, and of their
 * runs. Runs go on when another conversation is shown: `runs` tracks every one,
 * and their streamed text is kept so it is back when their conversation is.
 * The fields at the root are those of the conversation that has the focus.
 */
export function useAgentRun(toast: PushToast, onSettled: () => void) {
  const [views, setViews] = useState<Record<string, View>>({});
  const viewsRef = useRef(views);
  viewsRef.current = views;
  const [focusId, setFocusId] = useState<string | null>(null);
  const [runs, setRuns] = useState<Record<string, RunMark>>({});
  const runsRef = useRef(runs);
  runsRef.current = runs;
  /** Messages written while a conversation generates, until its run takes them. */
  const [queued, setQueued] = useState<Record<string, QueuedMessage[]>>({});
  /** Messages the runs took: the event can come before the reply that says one waits. */
  const taken = useRef(new Set<string>());
  /** Why the last run of a conversation failed, shown or not, until the next one or until dismissed. */
  const [failures, setFailures] = useState<Record<string, string>>({});
  /** Conversations on screen, known at once by the events that follow. */
  const shownRef = useRef<string[]>([]);
  const settledRef = useRef(onSettled);
  settledRef.current = onSettled;

  /** Changes what is shown of a conversation; one that is not on screen has nothing to change. */
  const patch = useCallback(
    (id: string, change: Partial<View> | ((view: View) => Partial<View>)) =>
      setViews((previous) => {
        const view = previous[id];
        if (!view) return previous;
        const next = typeof change === "function" ? change(view) : change;
        return { ...previous, [id]: { ...view, ...next } };
      }),
    [],
  );

  const setMark = useCallback((id: string, next: RunMark | null) => {
    setRuns((previous) => {
      const { [id]: _old, ...rest } = previous;
      return next ? { ...rest, [id]: next } : rest;
    });
  }, []);

  const setFailure = useCallback((id: string, message: string | null) => {
    setFailures((previous) => {
      if (!message && !(id in previous)) return previous;
      const { [id]: _old, ...rest } = previous;
      return message ? { ...rest, [id]: message } : rest;
    });
  }, []);

  // Text of the answer being written, per conversation.
  const buffers = useRef<Record<string, LiveTurn>>({});
  // The same as shown, once per frame.
  const [feed] = useState(createLiveFeed);
  // Its sub-agents at work, per conversation.
  const fleets = useRef<Record<string, SubAgent[]>>({});
  // Tokens arrive faster than the screen refreshes: paint once per frame.
  const frame = useRef(0);
  const flush = useCallback(() => {
    frame.current = 0;
    for (const id of shownRef.current) {
      const buffer = buffers.current[id];
      if (buffer) feed.write(id, { ...buffer });
      const agents = fleets.current[id];
      if (agents) patch(id, (view) => (view.agents === agents ? {} : { agents }));
    }
  }, [patch, feed]);
  const clearLive = useCallback(
    (id: string) => {
      delete buffers.current[id];
      feed.write(id, null);
    },
    [feed],
  );

  /** Puts a conversation on screen with the focus, and maybe others beside it. */
  const show = useCallback(
    (next: Session, beside: Session[] = []) => {
      const opened = [next, ...beside];
      const ids = opened.map((session) => session.id);
      shownRef.current = ids;
      setFocusId(next.id);
      for (const id of ids) {
        const buffer = buffers.current[id];
        if (buffer) feed.write(id, { ...buffer });
      }
      setViews((previous) =>
        Object.fromEntries(
          opened.map((session) => {
            const { id, messages } = session;
            // One that was already there stays as it is, its run included.
            const view = previous[id] ?? {
              ...NOTHING,
              session,
              messages,
              agents: fleets.current[id] ?? [],
            };
            return [id, view];
          }),
        ),
      );
      // Seen: a finished run no longer needs its dot.
      setRuns((previous) => {
        const seen = ids.filter((id) => previous[id] && previous[id].state !== "running");
        if (seen.length === 0) return previous;
        return Object.fromEntries(Object.entries(previous).filter(([id]) => !seen.includes(id)));
      });
    },
    [feed],
  );

  useEffect(() => {
    /** Updates the dot of the event's conversation, shown or not. */
    const track = (event: AgentEvent) => {
      const id = event.session_id;
      const shown = shownRef.current.includes(id);
      const before = fleets.current[id] ?? [];
      const agents = follow(before, event);
      if (agents !== before) {
        fleets.current[id] = agents;
        if (shown && !frame.current) frame.current = requestAnimationFrame(flush);
      }
      switch (event.type) {
        case "run_started":
          setMark(id, { state: "running" });
          setFailure(id, null);
          clearLive(id);
          // Its first message, or a scheduled task: the list must show it.
          settledRef.current();
          break;
        case "delta":
          if (event.kind === "tool_call") break;
          buffers.current[id] ??= { content: "", reasoning: "" };
          buffers.current[id][event.kind] += event.text;
          if (shown && !frame.current) frame.current = requestAnimationFrame(flush);
          break;
        case "restarted":
          clearLive(id);
          break;
        case "message":
          if (event.message.role === "assistant") clearLive(id);
          // A user message during a run is one that waited: the run took it.
          if (event.message.role === "user" && !toldByAgion(event.message)) {
            const read = event.message.id;
            taken.current.add(read);
            setQueued((previous) =>
              previous[id]?.some((item) => item.id === read)
                ? { ...previous, [id]: previous[id].filter((item) => item.id !== read) }
                : previous,
            );
          }
          break;
        case "approval_request": {
          const asked = { ...event, asked_at: Date.now() };
          setRuns((previous) => {
            const { approval, later = [] } = previous[id] ?? {};
            const mark: RunMark = approval
              ? { state: "running", approval, later: [...later, asked] }
              : { state: "running", approval: asked };
            return { ...previous, [id]: mark };
          });
          break;
        }
        case "approval_resolved":
          setRuns((previous) => {
            const current = previous[id];
            if (!current?.approval) return previous;
            return { ...previous, [id]: answered(current, event.call_id) };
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
          setMark(id, shown || event.cancelled ? null : { state: "failed" });
          if (!event.cancelled) setFailure(id, told(event.message));
          settledRef.current();
          break;
        }
      }
    };

    const handle = (event: AgentEvent) => {
      track(event);
      const id = event.session_id;
      if (!shownRef.current.includes(id)) return;
      switch (event.type) {
        case "run_started":
          patch(id, ({ session }) => ({
            messages: event.messages,
            session: session && { ...session, choice: event.choice ?? session.choice },
          }));
          break;
        case "goal":
          patch(id, ({ session }) => ({ session: session && { ...session, goal: event.goal } }));
          if (!event.goal) toast("success", "Objectif atteint.");
          break;
        case "warmed":
          patch(id, ({ session }) => ({
            session: session && { ...session, warmed_at: event.warmed_at },
          }));
          break;
        case "step":
          patch(id, { progress: { step: event.step, maxSteps: event.max_steps } });
          break;
        case "delta":
          if (event.kind === "tool_call") patch(id, { activity: `Prépare l'appel ${event.text}` });
          break;
        case "message":
          patch(id, ({ messages, activity }) => ({
            // Told again with what its answer rests on.
            messages: messages.some((message) => message.id === event.message.id)
              ? messages.map((message) =>
                  message.id === event.message.id ? event.message : message,
                )
              : [...messages, event.message],
            // At once: a sub-agent leaves the live ones as its result comes in.
            agents: fleets.current[id] ?? [],
            activity: event.message.role === "tool" ? null : activity,
            ...(event.message.role === "tool" && { calling: null }),
          }));
          break;
        case "tool_started":
          patch(id, {
            activity: told(event.summary),
            calling:
              event.name === "tell_session"
                ? {
                    id: event.call_id,
                    role: "tool",
                    content: null,
                    created_at: Date.now(),
                    meta: { tool: event.name, args: event.args },
                  }
                : null,
          });
          break;
        case "activity":
          patch(id, { activity: told(event.text) });
          break;
        case "context":
          patch(id, { context: { tokens: event.tokens, budget: event.budget } });
          break;
        case "context_compacted":
          patch(id, { context: { tokens: event.tokens, budget: event.budget } });
          toast("info", `Context compacté : ${event.summarized_messages} messages résumés.`);
          break;
        case "context_trimmed":
          toast(
            "warning",
            `Context plein : ${event.dropped} anciens messages ou résultats ne sont plus envoyés au model.`,
          );
          break;
        case "run_finished":
          patch(id, {
            ...IDLE,
            speed: {
              prefill: event.prefill_tokens_per_second,
              decode: event.tokens_per_second,
              estimated: event.prefill_estimated,
            },
          });
          void api
            .getSession(id)
            .then((fresh) => patch(id, { session: fresh, messages: fresh.messages }))
            .catch(() => undefined);
          break;
        case "warning":
          toast("error", told(event.message));
          break;
        case "error":
          patch(id, IDLE);
          if (event.cancelled) toast("info", told(event.message));
          break;
      }
    };

    const subscription = listen<AgentEvent>("agion://agent", (event) => handle(event.payload));
    return () => {
      void subscription.then((unlisten) => unlisten());
      cancelAnimationFrame(frame.current);
    };
  }, [toast, flush, clearLive, patch, setMark, setFailure]);

  /** Starts a run. False when the backend refused it: nothing was sent. */
  const start = async (id: string, request: () => Promise<void>): Promise<boolean> => {
    if (runs[id]?.state === "running") return false;
    setMark(id, { state: "running" });
    setFailure(id, null);
    try {
      await request();
      return true;
    } catch (cause) {
      setMark(id, null);
      // A toast, not the run error box: its "Relancer" would regenerate
      // the previous answer, since this message never reached the history.
      toast("error", errorMessage(cause));
      return false;
    }
  };

  /** One conversation on screen and what can be done with it. */
  const view = (id: string | null) => {
    const mark = id ? runs[id] : undefined;
    const running = mark?.state === "running";
    const approval = mark?.approval ?? null;
    return {
      ...((id && views[id]) || NOTHING),
      running,
      approval,
      queued: (id && queued[id]) || [],
      error: (id && failures[id]) || null,
      dismissError: () => id && setFailure(id, null),

      /** Takes back a message that waits. False when the run already has it. */
      withdraw: async (messageId: string): Promise<boolean> => {
        if (!id) return false;
        try {
          if (!(await api.withdrawMessage(id, messageId))) return false;
        } catch (cause) {
          toast("error", errorMessage(cause));
          return false;
        }
        setQueued((previous) => ({
          ...previous,
          [id]: (previous[id] ?? []).filter((item) => item.id !== messageId),
        }));
        return true;
      },

      send: async (
        text: string,
        attachments: Attachment[] = [],
        quotes: Quote[] = [],
      ): Promise<boolean> => {
        if (!id) return false;
        if (!running) {
          return start(id, () =>
            api.sendMessage(id, text, attachments, quotes).then(() => undefined),
          );
        }
        // The conversation generates: its run takes the message at its next step.
        try {
          const waiting = await api.sendMessage(id, text, attachments, quotes);
          if (waiting) {
            if (taken.current.has(waiting)) return true;
            setQueued((previous) => ({
              ...previous,
              [id]: [...(previous[id] ?? []), { id: waiting, text, attachments, quotes }],
            }));
          } else {
            // The run had just ended: this message started the next one.
            setMark(id, { state: "running" });
          }
          return true;
        } catch (cause) {
          toast("error", errorMessage(cause));
          return false;
        }
      },

      regenerate: () => void (id && start(id, () => api.regenerate(id))),

      /**
       * Has `model` summarise the conversation. Null when it failed. The error of
       * the last run stays: its "Relancer" then goes on with the new model.
       */
      compact: async (
        model: Config["model"],
        focus?: string,
        withoutModel?: boolean,
      ): Promise<Compacted | null> => {
        if (!id || running) return null;
        setMark(id, { state: "running" });
        patch(id, { activity: "Compacte la conversation" });
        try {
          const done = await api.compactSession(id, model, focus, withoutModel);
          // Counted again at the next message.
          patch(id, { context: null });
          return done;
        } catch (cause) {
          toast("error", errorMessage(cause));
          return null;
        } finally {
          setMark(id, null);
          patch(id, IDLE);
        }
      },

      stop: async () => {
        if (!id) return;
        try {
          await api.cancelRun(id);
        } catch (cause) {
          toast("info", errorMessage(cause));
        }
      },

      /** Allows or refuses, or answers with the value of a server's choice. */
      decide: async (decision: boolean | string) => {
        if (!id || !approval) return;
        setRuns((previous) =>
          previous[id] ? { ...previous, [id]: answered(previous[id], approval.call_id) } : previous,
        );
        try {
          const choice = typeof decision === "string" ? decision : undefined;
          await api.resolveApproval(approval.call_id, decision !== false, choice);
        } catch (cause) {
          toast("error", errorMessage(cause));
        }
      },
    };
  };

  /** A conversation on screen, as it is now; undefined for another one. */
  const loaded = useCallback((id: string) => viewsRef.current[id]?.session ?? undefined, []);
  /** A conversation changed in the settings of the list: name, folder, colour. */
  const setSession = useCallback((session: Session) => patch(session.id, { session }), [patch]);
  /** Shows a conversation taken back to an earlier message. */
  const rewound = useCallback(
    (session: Session) => {
      setFailure(session.id, null);
      patch(session.id, { session, messages: session.messages, context: null });
    },
    [patch, setFailure],
  );
  /** Forgets the waiting messages of a conversation, once they are given back to the user. */
  const dropQueued = useCallback((id: string) => {
    setQueued((previous) => {
      const { [id]: _dropped, ...rest } = previous;
      return id in previous ? rest : previous;
    });
  }, []);

  /** Conversations generating now, read again after the window was reloaded. */
  const resume = useCallback((ids: string[]) => {
    if (ids.length === 0) return;
    setRuns((previous) => {
      const next = { ...previous };
      for (const id of ids) if (!next[id]) next[id] = { state: "running" };
      return next;
    });
  }, []);

  return {
    ...view(focusId),
    live: feed,
    runs,
    view,
    show,
    loaded,
    focus: setFocusId,
    setSession,
    rewound,
    dropQueued,
    resume,
  };
}
