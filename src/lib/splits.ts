/** Conversations shown side by side, from left to right. At least two. */
export type Split = string[];

const STORAGE = "agion-splits";
const SIZES = "agion-pane-sizes";
/** Narrower, the composer's buttons no longer fit. `.is-split .main` in layout.css holds the same. */
export const MIN_WIDTH = 340;

export function storedSplits(): Split[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(STORAGE) ?? "[]");
    return Array.isArray(kept)
      ? kept.filter((item) => Array.isArray(item) && item.length > 1 && new Set(item).size > 1)
      : [];
  } catch {
    return [];
  }
}

function store(key: string, value: unknown) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    /* storage can be unavailable */
  }
}
export const storeSplits = (splits: Split[]) => store(STORAGE, splits);

/** Widths in pixels, from left to right. */
export interface Widths {
  widths: number[];
  /** They did not fit in the window: they stay as wide, and the row scrolls. */
  scrolls: boolean;
}
/** Widths the user gave to each group, by its conversations in order. */
export type Sizes = Record<string, Widths>;

export function storedSizes(): Sizes {
  try {
    return (JSON.parse(localStorage.getItem(SIZES) ?? "{}") as Sizes | null) ?? {};
  } catch {
    return {};
  }
}
export const storeSizes = (sizes: Sizes) => store(SIZES, sizes);

/**
 * Widths once the edge on the right of the one at place `at` moved by `by`. The
 * room comes from the closest ones first, each down to its least width. Only when
 * `room` is too small for all of them does the row get wider and scroll.
 */
export function resized(widths: number[], at: number, by: number, room: number): Widths {
  const next = [...widths];
  const sum = () => next.reduce((total, width) => total + width, 0);
  const over = Math.max(0, sum() - room);
  let wanted = Math.abs(by);
  // Never by zero: a pointer back where it started would search forever.
  const step = by > 0 ? 1 : -1;
  for (let giver = by > 0 ? at + 1 : at; giver >= 0 && giver < next.length; giver += step) {
    const given = Math.min(wanted, Math.max(0, next[giver] - MIN_WIDTH));
    next[giver] -= given;
    wanted -= given;
  }
  const given = Math.abs(by) - wanted;
  if (by > 0) {
    const tight = next.length * MIN_WIDTH > room;
    next[at] = Math.min(next[at] + given + (tight ? wanted : 0), Math.max(room, next[at]));
  } else {
    // A row that scrolls gets shorter first.
    next[at + 1] += Math.max(0, given - over);
  }
  return { widths: next, scrolls: sum() > room + 1 };
}

export const splitOf = (splits: Split[], id: string | null): Split | undefined =>
  splits.find((split) => id !== null && split.includes(id));

/** Takes conversations out of their groups. One left alone is no longer in a group. */
export const without = (splits: Split[], gone: (id: string) => boolean): Split[] =>
  splits.map((split) => split.filter((id) => !gone(id))).filter((split) => split.length > 1);

/**
 * Puts a conversation among those on screen, before the one at place `at`, or
 * last. One already there moves. A conversation is in one group at most: it
 * leaves the one it was in.
 */
export function placeBeside(splits: Split[], shown: string[], id: string, at: number): Split[] {
  const before = shown.slice(0, at).filter((other) => other !== id);
  const after = shown.slice(at).filter((other) => other !== id);
  const row = [...before, id, ...after];
  if (row.length < 2 || row.join() === shown.join()) return splits;
  return [...without(splits, (other) => row.includes(other)), row];
}
