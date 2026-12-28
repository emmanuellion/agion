// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { languageOf, localVoices, pieces, speak, spokenText, stopSpeaking } from "./speech";

test("keeps what is said, without the signs of Markdown", () => {
  const text = spokenText(
    [
      "## Titre **important** 🎉",
      "- [x] un `fichier` et [un lien](https://a.fr/b_(c)",
      "1. Voir https://www.exemple.fr/page?x=1",
      "",
      "```ts\nconst a = 1;\n```",
      "```mermaid\nflowchart LR\n```",
      "$$\nx^2\n$$",
      "| Nom | Prix |\n| --- | ---: |\n| Thé | 3 |",
      "Un mot *en italique*, 2 * 3 * 4 et snake_case_name.",
    ].join("\n"),
  );
  expect(text.split("\n")).toEqual([
    "Titre important.",
    expect.stringMatching(/^un fichier et un lien/),
    "Voir exemple.fr.",
    "Extrait de code.",
    "Schéma.",
    "Formule.",
    "Nom, Prix.",
    "Thé, 3.",
    "Un mot en italique, 2 * 3 * 4 et snake_case_name.",
  ]);
  expect(spokenText("Avant\n```\nnever closed")).toBe("Avant.\nExtrait de code.");
  expect(spokenText("  \n")).toBe("");
});

test("cuts a long text without losing a word", () => {
  const text = `${"Une phrase courte. ".repeat(30)}${"mot ".repeat(200)}${"x".repeat(500)}`;
  const found = pieces(text);
  expect(found.join(" ").split(/\s+/)).toEqual(text.trim().split(/\s+/));
  expect(found.filter((piece) => piece.length > 220)).toHaveLength(1);
  expect(pieces("Il vaut 3.14 environ. Voilà.")).toEqual(["Il vaut 3.14 environ. Voilà."]);
});

test("tells French from English", () => {
  expect(languageOf("The file is ready for you")).toBe("en");
  expect(languageOf("Le fichier est prêt pour toi")).toBe("fr");
  expect(languageOf("OK")).toBe("fr");
});

const spoken: { text: string; voice: { voiceURI: string }; onend?: () => void }[] = [];
const cancel = vi.fn();
let voices: object[] = [];
beforeEach(() => {
  spoken.length = 0;
  voices = [
    // As macOS lists them, every one of them the default.
    { voiceURI: "cloud", name: "En ligne", lang: "fr-FR", localService: false, default: true },
    { voiceURI: "amelie", name: "Amélie", lang: "fr-CA", localService: true, default: true },
    { voiceURI: "thomas", name: "Thomas", lang: "fr-FR", localService: true, default: true },
    { voiceURI: "thomas-small", name: "Thomas", lang: "fr-FR", localService: true, default: true },
    {
      voiceURI: "com.apple.speech.synthesis.voice.Albert",
      name: "Albert",
      lang: "en-US",
      localService: true,
      default: true,
    },
    { voiceURI: "sam", name: "Samantha", lang: "en-US", localService: true, default: true },
  ];
  vi.stubGlobal("SpeechSynthesisUtterance", function (this: { text: string }, text: string) {
    this.text = text;
  });
  vi.stubGlobal("speechSynthesis", {
    getVoices: () => voices,
    speak: (part: (typeof spoken)[number]) => spoken.push(part),
    cancel,
  });
});
afterEach(() => {
  stopSpeaking();
  vi.unstubAllGlobals();
  cancel.mockClear();
});

test("uses the chosen voice for its language, and never one of a service", () => {
  expect(speak("a", "Le fichier est prêt.", { voice: "amelie", rate: 1 })).toBeNull();
  expect(spoken[0].voice.voiceURI).toBe("amelie");
  speak("b", "The file is ready.", { voice: "amelie", rate: 1 });
  expect(spoken[1].voice.voiceURI).toBe("sam");
  expect(cancel).toHaveBeenCalledOnce();
  speak("c", "Le fichier est prêt.", { voice: "cloud", rate: 1 });
  expect(spoken[2].voice.voiceURI).toBe("thomas");
  expect(localVoices().map((voice) => voice.voiceURI)).toEqual(["amelie", "thomas", "sam"]);

  voices = [];
  expect(speak("d", "Le fichier est prêt.")).toBe("Aucune voix française installée");
  expect(speak("e", " ")).toBe("Rien à lire");
});

test("the end of a text that was replaced does not stop the new one", () => {
  speak("a", "Le premier.");
  speak("b", "Le second.");
  cancel.mockClear();
  spoken[0].onend?.();
  expect(cancel).not.toHaveBeenCalled();
  spoken[1].onend?.();
  expect(cancel).toHaveBeenCalledOnce();
});
