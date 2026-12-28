import type { BackupInfo, Message } from "./types";

export interface WorkFile {
  path: string;
  change: "created" | "changed" | "deleted";
}

interface Picture {
  path: string;
  label?: string;
}

/** What one request gave, shown under its answer. */
export interface Work {
  files: WorkFile[];
  pictures: Picture[];
  steps: { done: number; total: number } | null;
}

/** What one call of the agent did, read from its result. */
interface Facts {
  files: WorkFile[];
  pictures: Picture[];
  /** What the pictures show: a newer look at it replaces them. */
  subject: string;
  addresses: string[];
  /** The command that serves them, while it runs. */
  job: number | null;
  steps: Work["steps"];
}

const WRITERS = ["write_file", "edit_file", "office_create", "office_edit", "download_file"];
const SERVERS = ["run_command", "command_status", "browse", "browser_session"];
const ADDRESS = /https?:\/\/(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1?\]):\d{2,5}[^\s"'`<>()\\]*/g;
const NOTHING: Facts = {
  files: [],
  pictures: [],
  subject: "",
  addresses: [],
  job: null,
  steps: null,
};

/** One name per file, whatever the slashes. */
const nameOf = (path: string) => path.replace(/\\/g, "/").replace(/^\.\//, "");

export const isPage = (path: string) => /\.html?$/i.test(path);
/** Shown or played in the app; the same list as `preview` in local_path.rs. */
export const isMedia = (path: string) =>
  isImage(path) || /\.(mp3|wav|og[ga]|opus|m4a|aac|flac|mp4|m4v|mov|webm)$/i.test(path);
export const isImage = (path: string) => /\.(png|jpe?g|gif|webp|bmp|svg|avif|ico)$/i.test(path);

function filesOf(tool: string, result: Record<string, unknown>): WorkFile[] {
  const { path, files, source, destination } = result;
  if (WRITERS.includes(tool) && typeof path === "string") {
    const created = result.created === true || tool === "office_create" || tool === "download_file";
    return [{ path: nameOf(path), change: created ? "created" : "changed" }];
  }
  if (tool === "delete_path" && typeof path === "string") {
    return [{ path: nameOf(path), change: "deleted" }];
  }
  if (tool === "move_path" && typeof destination === "string") {
    const moved: WorkFile[] = [{ path: nameOf(destination), change: "created" }];
    if (typeof source === "string" && !result.copied) {
      moved.unshift({ path: nameOf(source), change: "deleted" });
    }
    return moved;
  }
  if ((tool === "apply_patch" || tool === "code_navigation") && Array.isArray(files)) {
    return files
      .filter((file) => typeof file === "string")
      .map((file) => ({ path: nameOf(file), change: "changed" }));
  }
  return [];
}

/** Sites of this computer named by the result of a call. */
function addressesOf(result: Record<string, unknown>, tool: string): string[] {
  // The own shell of another agent tells neither: Agion did not start that site and cannot show it.
  if (tool === "run_command" && !("running" in result) && !("exit_code" in result)) return [];
  const found = (JSON.stringify(result).match(ADDRESS) ?? []).map((text) => {
    const address = text.replace(/0\.0\.0\.0|\[::1?\]/, "localhost").replace(/[.,;:]+$/, "");
    return /:\d+$/.test(address) ? `${address}/` : address;
  });
  if (found.length > 0 || result.running !== true) return found;
  // Some servers write their address late, or never: the command has the port.
  const port = /(?:--port[=\s]+|http\.server\s+)(\d{2,5})/.exec(String(result.command))?.[1];
  return port ? [`http://localhost:${port}/`] : [];
}

function read(message: Message): Facts {
  const tool = message.meta?.tool ?? message.name;
  if (message.role !== "tool" || !tool || message.meta?.is_error) return NOTHING;
  let result: Record<string, unknown>;
  try {
    result = JSON.parse(message.content ?? "")?.result;
  } catch {
    return NOTHING;
  }
  if (!result || typeof result !== "object") return NOTHING;
  const { previews, items } = result;
  const addresses = SERVERS.includes(tool) ? addressesOf(result, tool) : [];
  const serves = addresses.length > 0 && result.running === true;
  return {
    files: filesOf(tool, result),
    // An image the model only looked at is not a result.
    pictures:
      Array.isArray(previews) && tool !== "view_image"
        ? previews.filter((item) => typeof item?.path === "string")
        : [],
    subject: String(result.url ?? result.path ?? tool),
    addresses,
    job: serves && typeof result.job_id === "number" ? result.job_id : null,
    steps:
      tool === "update_plan" && Array.isArray(items)
        ? { done: items.filter((item) => item?.status === "done").length, total: items.length }
        : null,
  };
}

// A long conversation is read again at each message: every result is parsed once.
const known = new WeakMap<Message, Facts>();
function factsOf(message: Message): Facts {
  let facts = known.get(message);
  if (!facts) known.set(message, (facts = read(message)));
  return facts;
}

const SHOWN_PICTURES = 4;

/** What the calls among `messages` gave in the end, or null when it is nothing to show. */
// shortcut: files written by a command or a Python script are not listed; compare the folder before and after if that matters.
export function workOf(messages: Message[]): Work | null {
  const files = new Map<string, WorkFile["change"]>();
  const pictures = new Map<string, Picture[]>();
  let steps: Work["steps"] = null;
  for (const message of messages) {
    const facts = factsOf(message);
    for (const { path, change } of facts.files) {
      const before = files.get(path);
      files.delete(path);
      // Created then deleted by the same work: nothing is left to tell.
      if (before === "created" && change === "deleted") continue;
      files.set(path, before === "created" ? before : change);
    }
    if (facts.pictures.length > 0) {
      pictures.delete(facts.subject);
      pictures.set(facts.subject, facts.pictures);
    }
    steps = facts.steps ?? steps;
  }
  if (files.size === 0 && pictures.size === 0) return null;
  return {
    files: Array.from(files, ([path, change]) => ({ path, change })),
    pictures: [...pictures.values()].flat().slice(-SHOWN_PICTURES),
    steps,
  };
}

/** The last site the agent started, by the number of its command. */
export function siteOf(messages: Message[]): number | null {
  return messages.reduce<number | null>((last, message) => factsOf(message).job ?? last, null);
}

/** Pages the agent works on, the best one to show first: a site that runs, then the latest file. */
export function pagesOf(messages: Message[]): string[] {
  const sites = new Set<string>();
  const files = new Set<string>();
  for (const message of messages) {
    const facts = factsOf(message);
    for (const address of facts.addresses) {
      sites.delete(address);
      sites.add(address);
    }
    for (const { path, change } of facts.files) {
      files.delete(path);
      if (change !== "deleted" && isPage(path)) files.add(path);
    }
  }
  return [...[...sites].reverse(), ...[...files].reverse()];
}

/** How many calls may have changed a page: it is shown again when this grows. */
export function changesIn(messages: Message[]): number {
  const risks = ["write", "destructive", "shell"];
  return messages.filter(({ meta }) => meta?.risk && risks.includes(meta.risk) && !meta.is_error)
    .length;
}

export interface Undo {
  /** Operations to undo, the latest first. */
  entries: BackupInfo[];
  /** A command ran, or a file was too large to be saved: that part stays. */
  partial: boolean;
  /** Something else changed the same files since. */
  overwrites: boolean;
  /** Everything was undone already. */
  done: boolean;
}

/** How to undo what a conversation did from `from` until `to`. */
export function undoOf(all: BackupInfo[], sessionId: string, from: number, to: number): Undo {
  const own = all.filter(
    (entry) => entry.session === sessionId && entry.created_at >= from && entry.created_at < to,
  );
  // A command saved the whole folder: undoing it here would take the user's own changes with it.
  const files = own.filter((entry) => !entry.command);
  const entries = files
    .filter((entry) => !entry.restored && entry.undoable)
    .sort((a, b) => b.created_at - a.created_at);
  return {
    entries,
    partial: own.some((entry) => entry.command || !entry.undoable),
    overwrites: all.some(
      (other) =>
        !own.includes(other) &&
        !other.command &&
        !other.restored &&
        entries.some(
          (entry) =>
            other.created_at > entry.created_at &&
            other.paths.some((path) => entry.paths.includes(path)),
        ),
    ),
    done: files.length > 0 && files.every((entry) => entry.restored),
  };
}
