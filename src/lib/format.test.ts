import { afterEach, expect, test, vi } from "vitest";
import type { Config } from "./types";
import {
  activeModelName,
  activeProfile,
  cn,
  dayBucket,
  formatBytes,
  formatDuration,
  formatNumber,
  formatTime,
  modelDisplayName,
  plural,
  prettyJson,
  riskLabel,
  shortcut,
  skillCall,
} from "./format";

/** Non-breaking spaces of French numbers, as plain spaces. */
const plain = (text: string) => text.replace(/\s/g, " ");

function config(model: Partial<Config["model"]>, model_path: string | null = null): Config {
  return {
    model_path,
    model: { provider: "api", active_profile: "p1", profiles: [], ...model },
  } as unknown as Config;
}

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("class names keep what is truthy, in order", () => {
  expect(cn("a", false, null, undefined, "", "b")).toBe("a b");
  expect(cn()).toBe("");
});

test("sizes pick their unit, with one decimal below ten", () => {
  expect(formatBytes(0)).toBe("0 o");
  expect(formatBytes(-5)).toBe("0 o");
  expect(formatBytes(Number.NaN)).toBe("0 o");
  expect(formatBytes(512)).toBe("512 o");
  expect(plain(formatBytes(1023))).toBe("1 023 o");
  expect(formatBytes(1024)).toBe("1 Ko");
  expect(formatBytes(1536)).toBe("1,5 Ko");
  expect(formatBytes(10.4 * 1024)).toBe("10 Ko");
  expect(formatBytes(5.6 * 1024 ** 3)).toBe("5,6 Go");
  // Nothing above the terabyte: it only grows.
  expect(plain(formatBytes(3000 * 1024 ** 4))).toBe("3 000 To");
});

test("plural adds an s above one only", () => {
  expect(plural(0, "étape")).toBe("0 étape");
  expect(plural(1, "étape")).toBe("1 étape");
  expect(plural(3, "étape")).toBe("3 étapes");
});

test("numbers are grouped the French way", () => {
  expect(plain(formatNumber(12_700))).toBe("12 700");
  expect(formatNumber(950)).toBe("950");
});

test("JSON is indented, and what cannot be serialised is still shown", () => {
  expect(prettyJson({ a: 1 })).toBe('{\n  "a": 1\n}');
  const loop: Record<string, unknown> = {};
  loop.self = loop;
  expect(prettyJson(loop)).toBe("[object Object]");
});

test("durations go from milliseconds to minutes", () => {
  expect(formatDuration(0)).toBe("0 ms");
  expect(formatDuration(999)).toBe("999 ms");
  expect(formatDuration(1000)).toBe("1.0 s");
  expect(formatDuration(59_949)).toBe("59.9 s");
  expect(formatDuration(60_000)).toBe("1 min 0 s");
  expect(formatDuration(125_400)).toBe("2 min 5 s");
});

test("the time of day shows seconds on request only", () => {
  const morning = new Date(2026, 0, 5, 9, 7, 3).getTime();
  expect(formatTime(morning)).toBe("09:07");
  expect(formatTime(morning, true)).toBe("09:07:03");
});

test("a risk has its French name, an unknown one a neutral name", () => {
  expect(riskLabel("read")).toBe("Lecture");
  expect(riskLabel("destructive")).toBe("Suppression");
  expect(riskLabel("shell")).toBe("Commande");
  expect(riskLabel("inconnu")).toBe("Action");
  expect(riskLabel()).toBe("Action");
});

test("a model is named by its file, on either kind of path", () => {
  expect(modelDisplayName(null)).toBe("Aucun model");
  expect(modelDisplayName("")).toBe("Aucun model");
  expect(modelDisplayName("/Users/moi/Models/olala-q5.gguf")).toBe("olala-q5.gguf");
  expect(modelDisplayName("C:\\Models\\olala-q5.gguf")).toBe("olala-q5.gguf");
  // A folder given with its last slash: the path itself, rather than nothing.
  expect(modelDisplayName("/Users/moi/Models/")).toBe("/Users/moi/Models/");
});

test("the model of the next message: the profile's model, its name, or the local file", () => {
  const deepseek = { id: "p1", name: "DeepSeek", model: "deepseek-flash" };
  const profiles = [
    deepseek,
    { id: "p2", name: "Autre", model: "" },
  ] as Config["model"]["profiles"];
  expect(activeProfile(config({ profiles }))).toBe(profiles[0]);
  expect(activeProfile(config({ profiles, active_profile: "absent" }))).toBeUndefined();

  expect(activeModelName(config({ profiles }))).toBe("deepseek-flash");
  expect(activeModelName(config({ profiles, active_profile: "p2" }))).toBe("Autre");
  expect(activeModelName(config({ profiles, active_profile: "absent" }))).toBe(
    "API non configurée",
  );
  expect(activeModelName(config({ provider: "local" }, "/m/Olala-q5.GGUF"))).toBe("Olala-q5");
  expect(activeModelName(config({ provider: "local" }))).toBe("Aucun model");
});

test("a date falls in the bucket the session list shows", () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 7, 15, 0, 0));
  const at = (day: number, hour: number) => new Date(2026, 11, day, hour, 0, 0).getTime();
  expect(dayBucket(at(7, 15))).toBe("Aujourd'hui");
  expect(dayBucket(at(7, 0))).toBe("Aujourd'hui");
  expect(dayBucket(at(6, 23))).toBe("Hier");
  expect(dayBucket(at(6, 0))).toBe("Hier");
  expect(dayBucket(at(5, 23))).toBe("Cette semaine");
  expect(dayBucket(at(1, 12))).toBe("Cette semaine");
  expect(dayBucket(new Date(2026, 10, 29, 12).getTime())).toBe("Ce mois-ci");
  expect(dayBucket(new Date(2026, 10, 8, 12).getTime())).toBe("Ce mois-ci");
  expect(dayBucket(new Date(2026, 10, 6, 12).getTime())).toBe("Plus ancien");
});

test("a shortcut is written the way of the platform", async () => {
  expect(shortcut("N")).toBe("Ctrl+N");
  // The platform is read once, when the module loads.
  vi.stubGlobal("navigator", { userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)" });
  vi.resetModules();
  const onMac = await import("./format");
  expect(onMac.shortcut("N")).toBe("⌘N");
});

test("a message calls the first enabled skill it names after a slash", () => {
  const skills = [
    { id: "skill-myatotug", name: "Build and replace" },
    { id: "maths:somme", name: "somme" },
    { id: "plan-2", name: "plan" },
  ];
  expect(skillCall(" /build-and-replace vite", skills)).toEqual({
    before: " ",
    call: "/build-and-replace",
    after: " vite",
  });
  expect(skillCall("/Maths:Somme\n1 2", skills)?.call).toBe("/Maths:Somme");
  expect(skillCall("/somme", skills)?.call).toBe("/somme");
  expect(skillCall("Lis /tmp/a puis\nfais /somme, et /plan-2", skills)).toEqual({
    before: "Lis /tmp/a puis\nfais ",
    call: "/somme",
    after: ", et /plan-2",
  });
  expect(skillCall("/plan fais /somme", skills)?.call).toBe("/somme");
  for (const text of [
    "",
    "/",
    "/build-and",
    "/inconnu",
    "/plan range",
    "et/somme",
    "`/somme`",
    "/somme/a.md",
    "/compact garde /somme",
  ])
    expect(skillCall(text, skills)).toBeNull();
});
