import { useEffect, useRef, useState } from "react";
import type { Attachment, Quote } from "../lib/types";
import { orphanText, storedDrafts, storeDrafts } from "../lib/drafts";

/** Texts and files not sent yet, by conversation. They outlive the window. */
export function useDrafts(known: string[]) {
  const [drafts, setDrafts] = useState<Record<string, string>>(() => storedDrafts().texts);
  /** Files joined to the next message, by conversation, like the drafts. */
  const [pending, setPending] = useState<Record<string, Attachment[]>>(() => storedDrafts().files);
  /** Earlier messages the next one refers to. */
  const [quotes, setQuotes] = useState<Record<string, Quote[]>>(() => storedDrafts().quotes);
  /** Deleted conversations: what was typed in them must not come back in a new one. */
  const deleted = useRef(new Set<string>());

  const save = useRef(() => {});
  save.current = () => {
    const left = <T>(all: Record<string, T>) =>
      Object.fromEntries(
        Object.entries(all).filter(([id]) => !deleted.current.has(id) || known.includes(id)),
      );
    storeDrafts({ texts: left(drafts), files: left(pending), quotes: left(quotes) });
  };
  useEffect(() => {
    const timer = window.setTimeout(() => save.current(), 400);
    return () => window.clearTimeout(timer);
  }, [drafts, pending, quotes, known.length]);
  useEffect(() => {
    const flush = () => save.current();
    window.addEventListener("pagehide", flush);
    return () => window.removeEventListener("pagehide", flush);
  }, []);

  /**
   * Once the conversations are known: forgets the drafts of those that are gone,
   * and gives the text typed in one that was never sent, to put in a new one.
   */
  const adopt = (ids: string[]): string | null => {
    const orphan = orphanText(drafts, ids);
    const kept = <T>(all: Record<string, T>) =>
      Object.fromEntries(Object.entries(all).filter(([id]) => ids.includes(id)));
    setDrafts(kept);
    setPending(kept);
    setQuotes(kept);
    return orphan;
  };

  return { drafts, setDrafts, pending, setPending, quotes, setQuotes, deleted, adopt };
}
