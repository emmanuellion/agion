import { agentOf, isAgentCall, type SubAgent } from "./agents";
import type { Message } from "./types";

/** What a sub-agent weighs next to the others: usual price ratios of the kinds of tokens. */
function weight({ usage, tokens }: SubAgent): number {
  if (!usage) return tokens ?? 0;
  const { prompt_tokens, cached_tokens, cache_write_tokens, completion_tokens } = usage;
  const fresh = Math.max(0, prompt_tokens - cached_tokens - cache_write_tokens);
  return fresh + 0.1 * cached_tokens + 1.25 * cache_write_tokens + 5 * completion_tokens;
}

/** The sub-agents that ended, from the most to the least costly. */
export function costliestAgents(messages: Message[]): SubAgent[] {
  return messages
    .filter((message) => message.role === "tool" && isAgentCall(message.name))
    .map(agentOf)
    .sort((a, b) => weight(b) - weight(a));
}

export interface ToolShare {
  name: string;
  calls: number;
  /** Tokens the model wrote to call it. */
  written: number;
  /** Tokens of its results. */
  read: number;
}

/** An estimate: providers count the tokens of a request, never those of one tool. */
const tokens = (text: string) => Math.ceil(text.length / 3);

/** The tools of the conversation, from the most to the least talkative. */
export function costliestTools(messages: Message[]): ToolShare[] {
  const tools = new Map<string, ToolShare>();
  for (const { role, name, content, meta } of messages) {
    if (role !== "tool") continue;
    const key = name || "?";
    const tool = tools.get(key) ?? { name: key, calls: 0, written: 0, read: 0 };
    tool.calls += 1;
    tool.written += tokens(JSON.stringify(meta?.args ?? ""));
    tool.read += tokens(content ?? "");
    tools.set(key, tool);
  }
  return [...tools.values()].sort((a, b) => b.written + b.read - (a.written + a.read));
}
