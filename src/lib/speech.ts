import { useSyncExternalStore } from "react";

/** Chromium goes silent in the middle of a long text: it is given piece by piece. */
const PIECE_CHARS = 220;

const FRENCH = /\b(le|la|les|des|une|est|pour|dans|que|et|sur|pas|avec)\b/gi;
const ENGLISH = /\b(the|and|is|are|of|to|for|with|that|this|you|not)\b/gi;

/** The two languages Agion is used in, told apart by their small words. */
export function languageOf(text: string): "fr" | "en" {
  const count = (words: RegExp) => text.match(words)?.length ?? 0;
  return count(ENGLISH) > count(FRENCH) ? "en" : "fr";
}

/** An answer as one would read it aloud: no code, no address, no Markdown sign. */
export function spokenText(markdown: string): string {
  return (
    markdown
      .replace(
        /^ {0,3}(`{3,}|~{3,})(.*)\n[\s\S]*?(?:^ {0,3}\1[`~]*[ \t]*$|$(?![\s\S]))/gm,
        (_, __, info) => (/^\s*mermaid/.test(info) ? "Schéma.\n" : "Extrait de code.\n"),
      )
      .replace(/\$\$[\s\S]*?\$\$|\\\[[\s\S]*?\\\]/g, "Formule.")
      .replace(/!\[([^\]]*)\]\((?:<[^>]*>|[^)]*)\)/g, "$1")
      .replace(/\[([^\]]+)\]\((?:<[^>]*>|[^)]*)\)/g, "$1")
      .replace(/<?https?:\/\/(?:www\.)?([^\s/>)]+)[^\s>)]*>?/g, "$1")
      .replace(/<\/?[a-z][^>]*>/gi, " ")
      // The line under the head of a table, and the horizontal rules.
      .replace(/^[ \t]*\|?[ \t:|-]*-{3,}[ \t:|-]*$/gm, "")
      .replace(/^[ \t]*\|(.*)\|[ \t]*$/gm, (_, cells: string) =>
        cells
          .split("|")
          .map((cell) => cell.trim())
          .filter(Boolean)
          .join(", "),
      )
      .replace(/^[ \t]*(?:#{1,6}|>+|[-*+]|\d+[.)])[ \t]+(?:\[[ xX]\][ \t]+)?/gm, "")
      .replace(/\*\*|__|~~|`/g, "")
      .replace(/(^|[\s(])[*_](\S(?:[^*_\n]*\S)?)[*_](?=[\s).,;:!?]|$)/gm, "$1$2")
      .replace(/\p{Extended_Pictographic}|\u{fe0f}/gu, "")
      .split("\n")
      .map((line) => line.replace(/\s+/g, " ").trim())
      .filter(Boolean)
      // A title or an item of a list ends like a sentence: the voice pauses there.
      .map((line) => (/[.!?…:;,]$/.test(line) ? line : `${line}.`))
      .join("\n")
  );
}

/** Sentences put together up to the length a voice takes at once. */
export function pieces(text: string): string[] {
  const found: string[] = [];
  for (const sentence of text.split(/(?<=[.!?…])\s+|\n/)) {
    for (const part of sentence.match(new RegExp(`.{1,${PIECE_CHARS}}(?:\\s|$)|\\S+`, "g")) ?? []) {
      const last = found[found.length - 1];
      if (last !== undefined && last.length + part.length < PIECE_CHARS) {
        found[found.length - 1] = `${last} ${part.trim()}`;
      } else if (part.trim()) {
        found.push(part.trim());
      }
    }
  }
  return found;
}

const engine = () => (typeof speechSynthesis === "undefined" ? null : speechSynthesis);

/** The old voices of macOS, kept by Apple for fun: bells, bubbles, a robot. */
const NOVELTY = "com.apple.speech.synthesis.voice.";

/** The voices of this computer, the best of each language first: the others
 * send the text to a service. */
export function localVoices(): SpeechSynthesisVoice[] {
  const seen = new Set<string>();
  return (engine()?.getVoices() ?? []).filter((voice) => {
    // macOS lists the same one twice, in two qualities.
    const name = `${voice.name} ${voice.lang}`;
    if (!voice.localService || voice.voiceURI.startsWith(NOVELTY) || seen.has(name)) return false;
    seen.add(name);
    return true;
  });
}

/** The voice of a language, with the accent of the system when it speaks it. */
function usualVoice(language: "fr" | "en", fits: SpeechSynthesisVoice[]) {
  const system = navigator.language.toLowerCase();
  const region = system.startsWith(language) ? system : { fr: "fr-fr", en: "en-us" }[language];
  const near = fits.filter((voice) => voice.lang.toLowerCase().replace("_", "-") === region);
  const from = near.length > 0 ? near : fits;
  return from.find((voice) => voice.default) ?? from[0];
}

/** Tells when the voices are known: they come a moment after the first request. */
export function onVoices(listener: () => void): () => void {
  const speech = engine();
  speech?.addEventListener?.("voiceschanged", listener);
  return () => speech?.removeEventListener?.("voiceschanged", listener);
}

let settings = { voice: "", rate: 1 };
/** From the settings: the address of a voice, "" to follow the language, and the speed. */
export function configureSpeech(voice: string, rate: number) {
  settings = { voice, rate };
  // The first request finds none: made now, they are there for the first click.
  engine()?.getVoices();
}

let speaking: string | null = null;
/** Kept until the end: the browser may forget one nobody holds, and never say it is over. */
let queue: SpeechSynthesisUtterance[] = [];
const listeners = new Set<() => void>();
function setSpeaking(id: string | null) {
  speaking = id;
  for (const listener of listeners) listener();
}

export function stopSpeaking(id?: string) {
  if (speaking === null || (id !== undefined && id !== speaking)) return;
  queue = [];
  engine()?.cancel();
  setSpeaking(null);
}

const NO_VOICE = {
  fr: "Aucune voix française installée",
  en: "Aucune voix anglaise installée",
};
/** Whether what `speak` answered can be solved by adding a voice. */
export const lacksVoice = (problem: string) => Object.values(NO_VOICE).includes(problem);

/** Reads `markdown` aloud under the name `id`. Returns what prevents it, if something does. */
export function speak(id: string, markdown: string, choice = settings): string | null {
  const speech = engine();
  if (!speech) return "Lecture indisponible";
  stopSpeaking();
  const text = spokenText(markdown);
  if (!text) return "Rien à lire";
  const language = languageOf(text);
  const fits = localVoices().filter((voice) => voice.lang.toLowerCase().startsWith(language));
  // One picked for French reads English badly: the language comes first.
  const voice = fits.find((item) => item.voiceURI === choice.voice) ?? usualVoice(language, fits);
  if (!voice) return NO_VOICE[language];

  const parts = pieces(text).map((part) => {
    const utterance = new SpeechSynthesisUtterance(part);
    utterance.voice = voice;
    utterance.lang = voice.lang;
    utterance.rate = choice.rate;
    return utterance;
  });
  queue = parts;
  const over = () => {
    // The end of a text stopped for another one says nothing of the new one.
    if (queue === parts) stopSpeaking();
  };
  parts[parts.length - 1].onend = over;
  for (const part of parts) {
    part.onerror = over;
    speech.speak(part);
  }
  setSpeaking(id);
  return null;
}

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};
/** The name of what is being read, null in silence. */
export function useSpeaking(): string | null {
  return useSyncExternalStore(subscribe, () => speaking);
}

export const canSpeak = () => engine() !== null;
