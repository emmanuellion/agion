export function cn(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(" ");
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 o";
  const units = ["o", "Ko", "Mo", "Go", "To"];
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

export function formatNumber(value: number): string {
  return new Intl.NumberFormat("fr-FR").format(value);
}

export function formatRelative(timestamp: number): string {
  const delta = Date.now() - timestamp;
  if (delta < 60_000) return "à l'instant";
  if (delta < 3_600_000) return `il y a ${Math.floor(delta / 60_000)} min`;
  if (delta < 86_400_000) return `il y a ${Math.floor(delta / 3_600_000)} h`;
  const date = new Date(timestamp);
  const today = new Date();
  if (date.toDateString() === today.toDateString()) {
    return date.toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
  }
  return date.toLocaleDateString("fr-FR", { day: "numeric", month: "short" });
}

export function truncate(value: string, max: number): string {
  if (value.length <= max) return value;
  return `${value.slice(0, max)}…`;
}

export function prettyJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function riskLabel(risk?: string): string {
  switch (risk) {
    case "read":
      return "Lecture";
    case "network":
      return "Réseau";
    case "write":
      return "Écriture";
    case "destructive":
      return "Suppression";
    case "shell":
      return "Commande";
    default:
      return "Action";
  }
}

export function riskTone(risk?: string): string {
  switch (risk) {
    case "read":
      return "read";
    case "network":
      return "network";
    case "write":
      return "write";
    case "destructive":
    case "shell":
      return "danger";
    default:
      return "neutral";
  }
}

export function modelDisplayName(path: string | null | undefined): string {
  if (!path) return "Aucun modèle";
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}
