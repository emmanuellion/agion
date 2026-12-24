import type { Palette } from "./types";

export const PALETTES: Array<{ id: Palette; label: string }> = [
  { id: "sable", label: "Sable" },
  { id: "ardoise", label: "Ardoise" },
  { id: "mousse", label: "Mousse" },
  { id: "encre", label: "Encre" },
  { id: "lagon", label: "Lagon" },
  { id: "lavande", label: "Lavande" },
  { id: "pivoine", label: "Pivoine" },
  { id: "miel", label: "Miel" },
];

/** Colours offered for a conversation and for the interface. */
export const COLORS: Array<[name: string, value: string]> = [
  ["Terre cuite", "#c6613f"],
  ["Rouge", "#d64545"],
  ["Orange", "#e08a1e"],
  ["Jaune", "#d4b106"],
  ["Vert", "#3f9d5a"],
  ["Bleu", "#3b82c4"],
  ["Violet", "#8b5fd0"],
  ["Rose", "#d0589b"],
];

const channels = (hex: string) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));

function luminance(hex: string): number {
  const [r, g, b] = channels(hex).map((value) => {
    const part = value / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** Contrast between two colours, from 1 to 21. */
export function contrast(a: string, b: string): number {
  const [low, high] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (high + 0.05) / (low + 0.05);
}

/** Least contrast for a button, a line or a large text to be seen (WCAG). */
const VISIBLE = 3;
/** Dark text, for the buttons too light for white. */
const INK = "#161512";

/**
 * The colour picked by the user, made readable: darkened on a light background,
 * lightened on a dark one, only as much as needed; and the text to write on it.
 */
export function accentFor(picked: string, dark: boolean): { accent: string; text: string } {
  const background = dark ? "#393835" : "#ebeae2";
  let accent = picked;
  for (let step = 1; contrast(accent, background) < VISIBLE && step <= 20; step += 1) {
    const mixed = channels(picked).map((value) => value + ((dark ? 255 : 0) - value) * step * 0.05);
    accent = `#${mixed.map((value) => Math.round(value).toString(16).padStart(2, "0")).join("")}`;
  }
  const text = contrast("#ffffff", accent) >= contrast(INK, accent) ? "#ffffff" : INK;
  return { accent, text };
}
