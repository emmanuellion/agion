import type { ModelChoice } from "./models";

const STORAGE = "agion-recent-models";
const KEPT = 4;

const same = (a: ModelChoice, b: ModelChoice) => a.profile === b.profile && a.model === b.model;

/** The last models picked, the newest first. */
export function recentModels(): ModelChoice[] {
  try {
    const kept: unknown = JSON.parse(localStorage.getItem(STORAGE) ?? "[]");
    return Array.isArray(kept) ? kept.filter((item) => item?.profile && item.model) : [];
  } catch {
    return [];
  }
}

export function noteModel(choice: ModelChoice) {
  const next = [choice, ...recentModels().filter((item) => !same(item, choice))].slice(0, KEPT);
  try {
    localStorage.setItem(STORAGE, JSON.stringify(next));
  } catch {
    /* storage can be unavailable */
  }
}
