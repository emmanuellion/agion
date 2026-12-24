import type { ApiProbe, Config, ReasoningEffort } from "./types";
import { activeProfile } from "./format";

/** Every level, from the least, as EFFORTS in config.rs. */
export const EFFORTS: Array<{ id: ReasoningEffort; label: string; description: string }> = [
  { id: "none", label: "None", description: "Réponse directe, la plus rapide." },
  { id: "minimal", label: "Minimal", description: "À peine de thinking." },
  { id: "low", label: "Low", description: "Un court temps de thinking." },
  {
    id: "medium",
    label: "Medium",
    description: "Adapté aux tâches qui enchaînent des tools.",
  },
  { id: "high", label: "High", description: "Pour les problèmes difficiles. Plus lent." },
  { id: "xhigh", label: "XHigh", description: "Pour les longs travaux délicats." },
  {
    id: "max",
    label: "Max",
    description: "Tout ce que le model peut donner. Le plus lent et le plus cher.",
  },
];

const USUAL: ReasoningEffort[] = ["none", "low", "medium", "high"];

/** Levels the model in use takes. Empty when it has none to set. */
export function effortsOf(config: Config, apiModels: Record<string, ApiProbe>): ReasoningEffort[] {
  const profile = config.model.provider === "api" ? activeProfile(config) : undefined;
  const known = profile && apiModels[profile.id]?.efforts?.[profile.model];
  return EFFORTS.map((effort) => effort.id).filter((id) => (known ?? USUAL).includes(id));
}

/** The level among those closest to the one wanted, the higher of two as close. */
export function fitEffort(effort: ReasoningEffort, levels: ReasoningEffort[]): ReasoningEffort {
  const rank = (level: ReasoningEffort) => EFFORTS.findIndex((item) => item.id === level);
  const distance = (level: ReasoningEffort) => Math.abs(rank(level) - rank(effort));
  return levels.reduce(
    (best, level) => (distance(level) <= distance(best) ? level : best),
    levels[0] ?? effort,
  );
}
