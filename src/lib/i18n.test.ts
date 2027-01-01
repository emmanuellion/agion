/// <reference types="vite/client" />
import { afterEach, describe, expect, test } from "vitest";
import { textsOf, translated } from "../../scripts/i18n.mjs";
import english from "../locales/en.json";
import backend from "../locales/en.backend.json";
import { formatBytes, plural } from "./format";
import { chosenLanguage, loadLanguage, t, told, toolDescription } from "./i18n";

const SOURCES = import.meta.glob<string>(["../**/*.{ts,tsx}", "!../**/*.test.{ts,tsx}"], {
  query: "?raw",
  import: "default",
  eager: true,
});
const [CATALOG] = Object.values(
  import.meta.glob<string>("../../src-tauri/src/tools/catalog.rs", {
    query: "?raw",
    import: "default",
    eager: true,
  }),
);

/** What reads like a sentence and is not one: classes, keys, commands. */
const NOT_WORDS = [
  /^(Escape|Enter|Tab|Delete|Backspace|Home|End)$/,
  /(^|\s)(is-\S+|\S+__\S+|\S+--\S+)(\s|$)/,
  /^(menu tokens cache|tool-risk risk-\{0\}|noreferrer noopener|sk-…|npm test)$/,
  /^(allow-scripts allow-same-origin allow-forms|color-mix\(.*\))$/,
  /^(Files|http:\/\/127\.0\.0\.1:…|noopener noreferrer|sudo agion adresse|Notification)$/,
  // What Agion writes to the agent, recognized in a message.
  /^\(Agion\) Une autre conversation/,
  // For the journal, which is in French.
  /^dictée sans texte, /,
  /^(npx prettier --write \{file\}|(codex|command-code|opencode auth|cursor-agent) login)$/,
];

afterEach(() => loadLanguage("fr"));

describe("the dictionaries", () => {
  test("every text of the interface has its English", () => {
    const missing = Object.entries(SOURCES)
      .filter(([file]) => !/testConfig|\/i18n\.ts$/.test(file))
      .flatMap(([file, code]) => [...textsOf(file, code).keys()].map((key) => ({ file, key })))
      .filter(({ key }) => !Object.hasOwn(english, key))
      .filter(({ key }) => !NOT_WORDS.some((pattern) => pattern.test(key)));
    // A new text goes to src/locales/en.json; one that no one reads, to NOT_WORDS.
    expect(missing).toEqual([]);
  });

  test("a translation keeps the values and the spaces around", () => {
    const values = (text: string) => [...text.matchAll(/\{\d+\}/g)].map(String).sort().join();
    for (const [key, text] of [...Object.entries(english), ...Object.entries(backend)]) {
      expect(values(text), key).toBe(values(key));
      expect(/\s$/.test(text), key).toBe(/\s$/.test(key));
    }
  });

  test("every tool has its title and what it does in English", () => {
    const all = (field: string) =>
      [...CATALOG.matchAll(new RegExp(`^ {8}${field}: "([^"]+)"`, "gm"))].map(([, text]) => text);
    expect(all("name").length).toBeGreaterThan(40);
    for (const text of [...all("name"), ...all("title")]) expect(backend).toHaveProperty([text]);
  });
});

test("the build turns the texts into calls, on the same lines", () => {
  const plugin = translated() as unknown as {
    buildStart(this: { addWatchFile(path: string): void }): void;
    transform(code: string, id: string): { code: string } | null;
  };
  plugin.buildStart.call({ addWatchFile: () => {} });
  const built = plugin.transform(
    'export const A = () => (\n  <p className="Annuler">\n    Annuler\n  </p>\n);\nplural(2, "étape");\n',
    "/projet/src/A.tsx",
  )!.code;
  expect(built).toMatch(/<p className="Annuler">\{__t\("Annuler"\s*\)\}<\/p>/);
  expect(built).toContain('plural(2, __t("étape"))');
  expect(built.split("\n")).toHaveLength(7);
  // Neither the tests nor what has no text.
  expect(plugin.transform('const a = "Annuler";', "/projet/src/A.test.tsx")).toBeNull();
  expect(plugin.transform("const a = 1;", "/projet/src/a.ts")).toBeNull();
});

test("the language of the settings, or the computer's", () => {
  expect(chosenLanguage("fr", "en-US")).toBe("fr");
  expect(chosenLanguage("en", "fr-FR")).toBe("en");
  expect(chosenLanguage("system", "fr-CA")).toBe("fr");
  expect(chosenLanguage("system", "de-DE")).toBe("en");
  // Settings of before the choice existed.
  expect(chosenLanguage(undefined, "en-US")).toBe("fr");
});

test("French says everything as it is written", () => {
  expect(t("Annuler")).toBe("Annuler");
  expect(t("Lire {0} et {1}", "a", 2)).toBe("Lire a et 2");
  expect(told("session introuvable")).toBe("session introuvable");
  expect(plural(0, "étape")).toBe("0 étape");
  expect(toolDescription({ name: "read_file", description: "Lit" })).toBe("Lit");
});

describe("in English", () => {
  const started = async () => loadLanguage("en");

  test("counts and sizes", async () => {
    await started();
    expect(t("Annuler")).toBe("Cancel");
    expect(t("Texte que personne n'a traduit {0}", 3)).toBe("Texte que personne n'a traduit 3");
    expect(plural(0, t("étape"))).toBe("0 steps");
    expect(plural(1, t("étape"))).toBe("1 step");
    expect(plural(2, "reply|replies")).toBe("2 replies");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3 MB");
  });

  test("what the backend says, whatever its first letter", async () => {
    await started();
    expect(told("session introuvable")).toBe("session not found");
    expect(told("Session introuvable")).toBe("Session not found");
    // Not one of its sentences: the error of a program stays whole.
    expect(told("error: no such file")).toBe("error: no such file");
  });

  test("what a tool does, its path left alone", async () => {
    await started();
    expect(told("Lire « Annuler.txt »")).toBe("Read “Annuler.txt”");
    expect(told("Déplacer « a.txt » vers « b.txt »")).toBe("Move “a.txt” to “b.txt”");
    expect(toolDescription({ name: "read_file", description: "Lit" })).not.toBe("Lit");
  });
});
