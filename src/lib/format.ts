import { language } from "./i18n";
import type { ApiProfile, Config } from "./types";

export function cn(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(" ");
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 o";
  const units = "o Ko Mo Go To".split(" ");
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const formatted = new Intl.NumberFormat("fr-FR", {
    maximumFractionDigits: value >= 10 ? 0 : 1,
  }).format(value);
  return `${formatted} ${units[unit]}`;
}

export const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.userAgent);

/** Shortcut as the platform writes it: ⌘N on a Mac, Ctrl+N elsewhere. */
export function shortcut(key: string): string {
  return MAC ? `⌘${key}` : `Ctrl+${key}`;
}

/** « 1 étape », « 3 étapes ». A word with its own plural gives both: "reply|replies". */
export function plural(count: number, word: string): string {
  const [one, many = `${one}s`] = word.split("|");
  // « 0 étape » in French, "0 steps" in English.
  const single = language === "en" ? count === 1 : count <= 1;
  return `${count} ${single ? one : many}`;
}

export function formatNumber(value: number): string {
  return new Intl.NumberFormat("fr-FR").format(value);
}

export function prettyJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${Math.floor(ms / 60_000)} min ${Math.round((ms % 60_000) / 1000)} s`;
}

export function formatTime(timestamp: number, seconds = false): string {
  return new Date(timestamp).toLocaleTimeString("fr-FR", {
    hour: "2-digit",
    minute: "2-digit",
    second: seconds ? "2-digit" : undefined,
  });
}

const RISK_LABELS: Record<string, string> = {
  read: "Lecture",
  network: "Réseau",
  write: "Écriture",
  destructive: "Suppression",
  shell: "Commande",
};

export function riskLabel(risk?: string): string {
  return (risk && RISK_LABELS[risk]) || "Action";
}

export function modelDisplayName(path: string | null | undefined): string {
  if (!path) return "Aucun model";
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

/** Name shown for the model the next message will use. */
export function activeModelName(config: Config): string {
  if (config.model.provider === "api") {
    const profile = activeProfile(config);
    return profile?.model || profile?.name || "API non configurée";
  }
  return modelDisplayName(config.model_path).replace(/\.gguf$/i, "");
}

export function activeProfile(config: Config): ApiProfile | undefined {
  return config.model.profiles.find((profile) => profile.id === config.model.active_profile);
}

/** Start of the day bucket a timestamp falls in, for the session list. */
export function dayBucket(timestamp: number): string {
  const day = 86_400_000;
  const midnight = new Date().setHours(0, 0, 0, 0);
  if (timestamp >= midnight) return "Aujourd'hui";
  if (timestamp >= midnight - day) return "Hier";
  if (timestamp >= midnight - 7 * day) return "Cette semaine";
  if (timestamp >= midnight - 30 * day) return "Ce mois-ci";
  return "Plus ancien";
}
