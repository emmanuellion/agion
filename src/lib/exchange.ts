import type { Message } from "./types";

/** Another conversation of the project, as an exchange names it. */
export interface Peer {
  id: string;
  title: string;
  running?: boolean;
  /** Files both changed. */
  shared: string[];
}

/** One crossing between this conversation and others. */
export interface Crossing {
  key: string;
  /** Written to it, read from it, looked at, or met on the same files. */
  kind: "said" | "heard" | "looked" | "met";
  text: string;
  peers: Peer[];
  /** What became of a message sent: still waited on, answered, or never will be. */
  state?: "waiting" | "answered" | "silent";
}

const HEARD =
  /^\(Agion\) Message de la conversation « (.*) » \(id ([^)\n]+)\)\n([^]*?)(?:\n\nIl vient d'un autre agent[^]*)?$/;
const MET = "(Agion) Une autre conversation en cours a changé les mêmes fichiers\n";
const FILE = /^- (.*) : « (.*) » \(id ([^)\n]+)\)$/gm;

const text = (value: unknown) => (typeof value === "string" ? value : "");
const list = (value: unknown) => (Array.isArray(value) ? value : []);

function seen(value: Record<string, unknown>): Peer {
  return {
    id: text(value.id),
    title: text(value.title),
    running: value.state === "running",
    shared: list(value.also_changed_by_you).map(text),
  };
}

function read(message: Message): Crossing | null {
  const key = message.id;
  const content = message.content ?? "";
  if (message.role === "user") {
    const heard = HEARD.exec(content);
    if (heard) {
      const peers = [{ id: heard[2], title: heard[1], shared: [] }];
      return { key, kind: "heard", text: heard[3].trim(), peers };
    }
    if (!content.startsWith(MET)) return null;
    const peers: Peer[] = [];
    for (const [, path, title, id] of content.matchAll(FILE)) {
      const known = peers.find((peer) => peer.id === id);
      if (known) known.shared.push(path);
      else peers.push({ id, title, shared: [path] });
    }
    return peers.length > 0 ? { key, kind: "met", text: "", peers } : null;
  }
  const tool = message.meta?.tool ?? message.name;
  if (message.role !== "tool" || message.meta?.is_error) return null;
  if (tool === "tell_session") {
    const args = (message.meta?.args ?? {}) as Record<string, unknown>;
    const peers = [{ id: text(args.id), title: "", shared: [] }];
    const said = { key, kind: "said" as const, text: text(args.message).trim(), peers };
    if (message.content === null) return { ...said, state: "waiting" };
    const { answered } = resultOf(content);
    if (typeof answered !== "boolean") return said;
    return { ...said, state: answered ? "answered" : "silent" };
  }
  if (tool !== "other_sessions") return null;
  const result = resultOf(content);
  if (result.id) {
    const last = list(result.last_lines)
      .map((line) => text(line?.agent))
      .filter(Boolean)
      .pop();
    return { key, kind: "looked", text: last ?? "", peers: [seen(result)] };
  }
  const peers = list(result.conversations).map(seen);
  // No one around: the plain line of the tool says it.
  return peers.length > 0 ? { key, kind: "looked", text: "", peers } : null;
}

function resultOf(content: string): Record<string, unknown> {
  try {
    return JSON.parse(content)?.result ?? {};
  } catch {
    return {};
  }
}

const known = new WeakMap<Message, Crossing | null>();
/** What a message of the thread shows of an exchange with other conversations, if it does. */
export function crossingOf(message: Message): Crossing | null {
  let crossing = known.get(message);
  if (crossing === undefined) known.set(message, (crossing = read(message)));
  return crossing;
}

/** Whether two crossings are with the same single conversation: one exchange. */
export const sameExchange = (a: Crossing, b: Crossing) =>
  a.peers.length === 1 && b.peers.length === 1 && a.peers[0].id === b.peers[0].id;
