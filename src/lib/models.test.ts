import { expect, test } from "vitest";
import { testConfig } from "./testConfig";
import type { ApiProfile, Config } from "./types";
import { modelGroups, setSubagentsAllowed, subagentAllowed, withModel } from "./models";

const profile = { id: "p", name: "Revendeur", model: "opus", context_window: 1 } as ApiProfile;
const config: Config = {
  ...testConfig,
  model_path: "C:\\m\\petit.gguf",
  model: { provider: "api", active_profile: "p", profiles: [profile] },
};
const probe = (count: number) => ({
  p: {
    models: ["opus", ...Array.from({ length: count }, (_, index) => `m${index}`)],
    context_windows: { m1: 64_000 },
    text_only: ["m2"],
    messages_only: ["m2"],
    latency_ms: 1,
  },
});
const gguf = (path: string) => ({ path, name: path, size: 1, source: "" });

test("the list holds every model of every connection, and the files of this computer", () => {
  const groups = modelGroups(config, probe(200), [
    gguf("C:\\m\\petit.gguf"),
    gguf("D:\\autre.gguf"),
  ]);
  expect(groups.map((group) => [group.name, group.models.length])).toEqual([
    ["Sur cet ordinateur", 2],
    ["Revendeur", 201],
  ]);
  // A service that does not answer still has its own model.
  expect(modelGroups(config, {}, [])[1].models.map((item) => item.model)).toEqual(["opus"]);
});

test("a provider offers all of its models, and what the user set for one wins over its list", () => {
  const models = [
    { name: "m1", context_window: 32_000 },
    { name: "cache", context_window: 9_000 },
  ];
  const provider = {
    ...config,
    model: { ...config.model, profiles: [{ ...profile, models }] },
  };
  const [, group] = modelGroups(provider, probe(3), []);
  expect(group.models.map((item) => item.model)).toEqual(["opus", "m0", "m1", "m2", "cache"]);
  const used = (index: number) => withModel(provider, group.models[index]).model.profiles[0];
  expect(used(2)).toMatchObject({ model: "m1", context_window: 32_000, text_only: false });
  // Said to read no images, and served in the other format.
  expect(used(3)).toMatchObject({ model: "m2", text_only: true, messages_api: true });
  expect(used(0)).toMatchObject({ model: "opus", text_only: false, messages_api: false });
});

test("picking a model sets its connection, its window or its file", () => {
  const api = withModel(config, { profile: "p", model: "m1", contextWindow: 64_000 });
  expect(api.model.profiles[0]).toMatchObject({ model: "m1", context_window: 64_000 });
  const local = withModel(config, { profile: "local", model: "D:\\autre.gguf" });
  expect([local.model.provider, local.model_path]).toEqual(["local", "D:\\autre.gguf"]);
});

test("a model is kept from the sub-agents, and a reseller only offers what was picked", () => {
  const [, small] = modelGroups(config, probe(3), []);
  expect(subagentAllowed(config, small, "opus")).toBe(true);
  const rules = setSubagentsAllowed(config, small, ["opus"], false);
  // The others keep what the screen shows, even once the list is too long for the default.
  expect(rules).toHaveLength(4);
  const banned = { ...config, agent: { ...config.agent, subagent_models: rules } };
  expect(subagentAllowed(banned, small, "opus")).toBe(false);
  const [, grown] = modelGroups(banned, probe(200), []);
  expect(["opus", "m1", "m150"].map((name) => subagentAllowed(banned, grown, name))).toEqual([
    false,
    true,
    false,
  ]);

  const [, reseller] = modelGroups(config, probe(200), []);
  expect(subagentAllowed(config, reseller, "opus")).toBe(true);
  expect(subagentAllowed(config, reseller, "m1")).toBe(false);
  const one = setSubagentsAllowed(config, reseller, ["m1"], true);
  expect(one.filter((rule) => rule.allowed).map((rule) => rule.model)).toEqual(["opus", "m1"]);
  // All at once, then none: the rules of another connection stay.
  const other = { profile: "q", model: "m1", allowed: false };
  const all = reseller.models.map((item) => item.model);
  const start = { ...config, agent: { ...config.agent, subagent_models: [other] } };
  const everything = setSubagentsAllowed(start, reseller, all, true);
  const full = { ...config, agent: { ...config.agent, subagent_models: everything } };
  expect(all.every((model) => subagentAllowed(full, reseller, model))).toBe(true);
  const nothing = setSubagentsAllowed(full, reseller, all, false);
  expect(nothing[0]).toEqual(other);
  expect(nothing.some((rule) => rule.allowed)).toBe(false);
});
