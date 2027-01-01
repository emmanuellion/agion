import type { Attachment, Quote } from "./types";

const STORAGE = "agion-drafts";

/** What is typed and joined but not sent, by conversation. */
export interface Drafts {
  texts: Record<string, string>;
  files: Record<string, Attachment[]>;
  quotes: Record<string, Quote[]>;
}

const filled = <T extends { length: number }>(all: Record<string, T> | undefined) =>
  Object.fromEntries(Object.entries(all ?? {}).filter(([, item]) => item?.length > 0));

export function storedDrafts(): Drafts {
  try {
    const kept = JSON.parse(localStorage.getItem(STORAGE) ?? "{}") as Partial<Drafts> | null;
    return {
      texts: filled(kept?.texts),
      files: filled(kept?.files),
      quotes: filled(kept?.quotes),
    };
  } catch {
    return { texts: {}, files: {}, quotes: {} };
  }
}

export function storeDrafts(drafts: Drafts) {
  try {
    const kept = {
      texts: filled(drafts.texts),
      files: filled(drafts.files),
      quotes: filled(drafts.quotes),
    };
    localStorage.setItem(STORAGE, JSON.stringify(kept));
  } catch {
    /* storage can be unavailable or full */
  }
}

/**
 * Text typed in conversations that never got a message: those are not written to
 * the disk, so they are gone after a restart. Null when there is none.
 */
export function orphanText(texts: Record<string, string>, known: string[]): string | null {
  const left = Object.entries(texts).filter(([id, text]) => !known.includes(id) && text.trim());
  return left.length > 0 ? left.map(([, text]) => text).join("\n\n") : null;
}
