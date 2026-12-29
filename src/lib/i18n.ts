import { createElement, Fragment, type ReactNode } from "react";

/**
 * The interface is written in French, and each French text is the key of its
 * English translation. The build (scripts/i18n.mjs) wraps the texts of the
 * components in `t` and `x`; what the backend says goes through `told`.
 */
export type Language = "fr" | "en";
type Dictionary = Record<string, string>;

export let language: Language = "fr";
let interfaceTexts: Dictionary = {};
/** Sentences of the backend, French → English. */
let backendTexts = new Map<string, string>();
/** Those with values in them: the pattern that finds the values, and the sentence to put them in. */
type Pattern = { start: string; pattern: RegExp; text: string };
let backendPatterns: Pattern[] = [];
const toldBefore = new Map<string, string>();

/** The language of the settings; "system" follows the computer's. */
export function chosenLanguage(setting: string | undefined, system = navigator.language): Language {
  if (setting === "fr" || setting === "en") return setting;
  return setting === "system" && !/^fr\b/i.test(system) ? "en" : "fr";
}

/** To call before the components are imported: some texts are read once, at import. */
export async function loadLanguage(next: Language) {
  const [texts, backend] =
    next === "en"
      ? await Promise.all([import("../locales/en.json"), import("../locales/en.backend.json")])
      : [];
  interfaceTexts = (texts?.default as Dictionary) ?? {};
  const sentences = Object.entries((backend?.default as Dictionary) ?? {});
  backendTexts = new Map(sentences);
  // The most written comes first: « {0} dépassé » would take what « le délai de {0} dépassé » knows.
  backendPatterns = sentences
    .filter(([key]) => key.includes("{0}"))
    .sort(([a], [b]) => b.length - a.length)
    .map(compiled);
  toldBefore.clear();
  language = next;
}

const VALUE = /\{(\d+)\}/;

function compiled([key, text]: [string, string]): Pattern {
  const pieces = key.split(VALUE);
  const source = pieces
    .map((piece, index) => (index % 2 ? "([^]*?)" : piece.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")))
    .join("");
  return { start: pieces[0], pattern: new RegExp(`^${source}$`), text };
}

/** The text in the chosen language, its values put back in. */
export function t(key: string, ...values: unknown[]): string {
  const text = interfaceTexts[key] ?? key;
  return text.split(VALUE).reduce((all, piece, index) => {
    if (index % 2 === 0) return all + piece;
    return all + (Number(piece) < values.length ? String(values[Number(piece)]) : `{${piece}}`);
  }, "");
}

/** The same with elements among the values: « il reste <b>3</b> fichiers ». */
export function x(key: string, ...values: ReactNode[]): ReactNode {
  const pieces = (interfaceTexts[key] ?? key).split(VALUE);
  return createElement(
    Fragment,
    null,
    ...pieces.map((piece, index) => (index % 2 ? values[Number(piece)] : piece)),
  );
}

/**
 * What the backend says, in the chosen language: errors, summaries, notices.
 * The backend only speaks French, its journal included. A sentence without a
 * translation, or that is not its own (an error of the system), stays as is.
 */
export function told(text: string): string {
  if (!backendTexts.size || !text) return text;
  const before = toldBefore.get(text);
  if (before !== undefined) return before;
  const found = translation(text);
  // Outputs and errors never end: what was translated is kept, not without bound.
  if (toldBefore.size > 2000) toldBefore.clear();
  toldBefore.set(text, found);
  return found;
}

function translation(text: string): string {
  const whole = sentence(text) ?? sentence(otherCase(text)) ?? action(text);
  if (whole !== null)
    return /^\p{Lu}/u.test(text) ? whole[0].toUpperCase() + whole.slice(1) : whole;
  // « Ce qui a raté : pourquoi » puts two sentences end to end.
  for (let at = text.indexOf(" : "); at > 0; at = text.indexOf(" : ", at + 1)) {
    const what = text.slice(0, at);
    const known = sentence(what) ?? sentence(otherCase(what));
    if (known !== null) return `${known}: ${told(text.slice(at + 3))}`;
  }
  return text;
}

/** An error starts in lower case, and with a capital once shown alone. */
const otherCase = (text: string) => {
  const upper = text[0].toUpperCase();
  return (text[0] === upper ? text[0].toLowerCase() : upper) + text.slice(1);
};

/** Beyond, it is the output of a program and not a sentence. */
const LONGEST = 4000;

function sentence(text: string): string | null {
  const exact = backendTexts.get(text);
  if (exact !== undefined) return exact;
  if (text.length > LONGEST) return null;
  for (const { start, pattern, text: target } of backendPatterns) {
    if (!text.startsWith(start)) continue;
    const values = pattern.exec(text);
    if (!values) continue;
    return target.split(VALUE).reduce((all, piece, index) => {
      if (index % 2 === 0) return all + piece;
      const value = values[Number(piece) + 1];
      // Between quotes, a name or a command: never a sentence of the backend.
      return all + (/[“`]$/.test(all) ? value : told(value));
    }, "");
  }
  return null;
}

/** What a tool does: « Déplacer « a.txt » vers « b.txt » (raison) ». */
const ACTION =
  /^([^«(]+?)(?: « ([^]+?) »)?(?: (vers|dans|serveur|à) « ([^]+?) »)?(?: \(([^]+)\))?$/;

function action(text: string): string | null {
  if (text.length > LONGEST) return null;
  const [, title, subject, word, other, error] = ACTION.exec(text) ?? [];
  const known = title && backendTexts.get(title);
  if (!known) return null;
  return [
    known,
    subject && `“${subject}”`,
    other && `${backendTexts.get(word)} “${other}”`,
    error && `(${told(error)})`,
  ]
    .filter(Boolean)
    .join(" ");
}

/** What a tool is for: its own description is written for the model, in French. */
export function toolDescription(tool: { name: string; description: string }): string {
  return backendTexts.get(tool.name) ?? tool.description;
}
