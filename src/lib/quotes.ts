import type { Message, Quote, SessionSummary } from "./types";

/** Past this the start is enough: the model still has the message itself. */
const MAX = 4000;

/** What is selected on screen inside `root`, or nothing. */
export function selectedIn(root: Element | null | undefined): string {
  const selection = window.getSelection();
  if (!root || !selection || selection.isCollapsed) return "";
  const inside = [selection.anchorNode, selection.focusNode].every((node) => root.contains(node));
  return inside ? selection.toString().trim() : "";
}

/** A message to refer to: the passage selected in it, else all of it. */
export function quoteOf(message: Message, passage = ""): Quote {
  const text = passage || (message.content ?? "").trim();
  return {
    id: message.id,
    role: message.role === "user" ? "user" : "assistant",
    text: text.length > MAX ? `${text.slice(0, MAX).trimEnd()} […]` : text,
  };
}

/** A conversation another one can refer to. */
export interface Reference {
  id: string;
  title: string;
  updated_at: number;
  /** In the same project. */
  near: boolean;
}

type Placed = Pick<SessionSummary, "id" | "chat" | "collection" | "workspace">;

/** The other conversations: those of the same project first, the latest before the others. */
export function referencesFor<T extends Placed>(
  current: T | null,
  sessions: SessionSummary[],
  folderOf: (session: T | SessionSummary) => string,
): Reference[] {
  const near = (other: SessionSummary) => {
    if (!current) return false;
    if (current.collection || other.collection) return current.collection === other.collection;
    return !current.chat && !other.chat && folderOf(current) === folderOf(other);
  };
  return sessions
    .filter((other) => other.id !== current?.id)
    .map((other) => ({
      id: other.id,
      title: other.title,
      updated_at: other.updated_at,
      near: near(other),
    }))
    .sort((a, b) => Number(b.near) - Number(a.near) || b.updated_at - a.updated_at);
}

/** Refers to a conversation as a whole. */
export function quoteOfSession({ id, title }: Pick<Reference, "id" | "title">): Quote {
  return { id, role: "user", text: "", session: { id, title } };
}

/** Adds passages to those already there, each of them once. */
export function withQuotes(quotes: Quote[] | undefined, more: Quote[]): Quote[] {
  const all = [...(quotes ?? [])];
  for (const quote of more) {
    if (!all.some(({ id, text }) => id === quote.id && text === quote.text)) all.push(quote);
  }
  return all;
}

/** The passage on a line or two, without the signs of Markdown. */
export function excerpt(text: string): string {
  return text
    .slice(0, 400)
    .replace(/```\S*/g, " ")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/^\s*(#{1,6}|>|[-*])\s+/gm, "")
    .replace(/\*\*|`/g, "")
    .replace(/\s+/g, " ")
    .trim();
}
