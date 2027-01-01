import { useLayoutEffect, useReducer, useRef } from "react";

/** Text of an answer being written. */
export interface LiveTurn {
  content: string;
  reasoning: string;
}

/**
 * The answers being written, by conversation. They change at every frame: kept out
 * of the state of the app, only what shows them is drawn again.
 */
export interface LiveFeed {
  read: (id: string | null) => LiveTurn | null;
  subscribe: (id: string | null, onChange: () => void) => () => void;
}

export function createLiveFeed(): LiveFeed & {
  write: (id: string, turn: LiveTurn | null) => void;
} {
  const turns = new Map<string, LiveTurn>();
  const watchers = new Set<{ id: string | null; onChange: () => void }>();
  return {
    read: (id) => (id !== null && turns.get(id)) || null,
    subscribe: (id, onChange) => {
      const watcher = { id, onChange };
      watchers.add(watcher);
      return () => void watchers.delete(watcher);
    },
    write: (id, turn) => {
      if (turn) turns.set(id, turn);
      else if (!turns.delete(id)) return;
      for (const watcher of [...watchers]) if (watcher.id === id) watcher.onChange();
    },
  };
}

/** What `pick` takes from the answer being written; draws again only when that changes. */
export function useLive<T>(
  feed: LiveFeed,
  id: string | null,
  pick: (turn: LiveTurn | null) => T,
): T {
  const [, redraw] = useReducer((count: number) => count + 1, 0);
  const value = pick(feed.read(id));
  const shown = useRef(value);
  shown.current = value;
  const picks = useRef(pick);
  picks.current = pick;
  // Not useSyncExternalStore: it draws at once, before the message that replaces the
  // text, which would blink. This way React draws both together.
  useLayoutEffect(
    () =>
      feed.subscribe(id, () => {
        if (picks.current(feed.read(id)) !== shown.current) redraw();
      }),
    [feed, id],
  );
  return value;
}
