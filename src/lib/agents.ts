import type { AgentEvent, Message, Risk, SubAgentUsage } from "./types";

/** One action of a sub-agent. */
export interface AgentStep {
  id: string;
  summary: string;
  risk: Risk;
  at: number;
  /** Null while it runs. */
  duration: number | null;
  failed: boolean;
  /** It started with a request for approval. */
  asks?: boolean;
}

/** A sub-agent, at work or over. */
export interface SubAgent {
  /** The call that started it. */
  id: string;
  task: string;
  model: string | null;
  /** The effort it runs with, when known. */
  effort: string | null;
  state: "queued" | "working" | "done" | "failed";
  startedAt: number | null;
  endedAt: number | null;
  steps: AgentStep[];
  tokens: number | null;
  /** What it added to the conversation: prompt, completion, cache. */
  usage: SubAgentUsage | null;
  /** What it writes and thinks at its current step. */
  text: string;
  reasoning: string;
  /** Its conclusion, or why it failed. */
  answer: string;
}

/** Agion's own sub-agents, then those of Claude Code. */
const CALLS = ["delegate", "Task", "Agent"];
export const isAgentCall = (name?: string | null) => Boolean(name && CALLS.includes(name));

const text = (value: unknown) => (typeof value === "string" ? value : "");

function called(id: string, args: unknown): SubAgent {
  const { task, prompt, description, model, effort } = (args ?? {}) as Record<string, unknown>;
  return {
    id,
    task: text(task) || text(description) || text(prompt) || "Mission",
    model: text(model) || null,
    effort: text(effort) || null,
    state: "queued",
    startedAt: null,
    endedAt: null,
    steps: [],
    tokens: null,
    usage: null,
    text: "",
    reasoning: "",
    answer: "",
  };
}

/** What an event of the sub-agent itself changes. */
function advance(agent: SubAgent, event: AgentEvent, now: number): SubAgent {
  const next: SubAgent = { ...agent, state: "working", startedAt: agent.startedAt ?? now };
  switch (event.type) {
    case "step":
    case "restarted":
      return { ...next, text: "", reasoning: "" };
    case "delta":
      if (event.kind === "content") next.text += event.text;
      if (event.kind === "reasoning") next.reasoning += event.text;
      return next;
    case "tool_started": {
      const { call_id: id, summary, risk, needs_approval: asks } = event;
      const step = { id, summary, risk, asks, at: now, duration: null, failed: false };
      return { ...next, steps: [...agent.steps, step] };
    }
    case "tool_finished": {
      const end = { duration: event.duration_ms, failed: !event.ok };
      if (agent.steps.some((step) => step.id === event.call_id)) {
        next.steps = agent.steps.map((step) =>
          step.id === event.call_id ? { ...step, ...end } : step,
        );
      } else {
        // Refused or already known: it never started.
        const { call_id: id, summary } = event;
        next.steps = [...agent.steps, { id, summary, risk: "read", at: now, ...end }];
      }
      return next;
    }
    default:
      return next;
  }
}

/** The sub-agents of a run after `event`; the same list when it changes nothing. */
export function follow(agents: SubAgent[], event: AgentEvent, now = Date.now()): SubAgent[] {
  const change = (id: string, to: (agent: SubAgent) => SubAgent) =>
    agents.some((agent) => agent.id === id)
      ? agents.map((agent) => (agent.id === id ? to(agent) : agent))
      : agents;
  switch (event.type) {
    case "run_started":
    case "run_finished":
    case "error":
      return agents.length > 0 ? [] : agents;
    case "tool_started":
      return isAgentCall(event.name) ? [...agents, called(event.call_id, event.args)] : agents;
    case "sub_agent":
      return change(event.call_id, (agent) => advance(agent, event.event, now));
    case "sub_agent_ended":
      return change(event.call_id, (agent) => ({
        ...agent,
        state: event.ok ? "done" : "failed",
        endedAt: now,
        answer: event.answer,
        model: event.model ?? agent.model,
        effort: event.effort ?? agent.effort,
        usage: event.usage ?? agent.usage,
      }));
    case "message": {
      // Its result joined the conversation, which shows it from now on. One in
      // the background has none yet: it stays until the run ends.
      const id = event.message.tool_call_id;
      if (inBackground(event.message)) return agents;
      return agents.some((agent) => agent.id === id)
        ? agents.filter((agent) => agent.id !== id)
        : agents;
    }
    default:
      return agents;
  }
}

type Output = {
  result?: { answer?: unknown; text?: unknown; background?: unknown };
  error?: unknown;
} | null;

function outputOf(message: Message): Output {
  try {
    return JSON.parse(message.content ?? "");
  } catch {
    // Too long, it was cut: shown as it is.
    return null;
  }
}

/** The agent went on without waiting for this one. */
export const inBackground = (message: Message) =>
  isAgentCall(message.meta?.tool ?? message.name) && outputOf(message)?.result?.background === true;

/** What Agion itself tells the agent during a run, stored as a message of the user. */
const TOLD = "(Agion) ";
export const toldByAgion = (message: Message) =>
  message.role === "user" && Boolean(message.content?.startsWith(TOLD));

function read(message: Message): SubAgent {
  const { args, agent, duration_ms = 0, is_error } = message.meta ?? {};
  const output = outputOf(message);
  const { answer, text: told } = output?.result ?? {};
  const startedAt = agent?.started_at ?? message.created_at - duration_ms;
  const called_ = called(message.tool_call_id ?? message.id, args);
  const apart = output?.result?.background === true;
  const stopped = apart && !agent?.ended_at;
  return {
    ...called_,
    model: text(agent?.model) || called_.model,
    effort: text(agent?.effort) || called_.effort,
    state: is_error || stopped || agent?.error ? "failed" : "done",
    startedAt,
    endedAt: agent?.ended_at ?? startedAt + duration_ms,
    steps: (agent?.steps ?? []).map(
      ({ duration_ms: duration, is_error: failed, ...step }, index) => ({
        ...step,
        id: String(index),
        duration,
        failed,
      }),
    ),
    tokens: agent?.tokens ?? null,
    usage: (agent?.usage as SubAgentUsage | undefined) ?? null,
    answer: apart
      ? agent?.answer || agent?.error || (stopped ? "Arrêté avant la fin" : "")
      : text(answer) || text(told) || text(output?.error) || (message.content ?? ""),
  };
}

const known = new WeakMap<Message, SubAgent>();
/** The sub-agent behind a stored result. */
export function agentOf(message: Message): SubAgent {
  let agent = known.get(message);
  if (!agent) known.set(message, (agent = read(message)));
  return agent;
}
