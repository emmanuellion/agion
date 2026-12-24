import { expect, test } from "vitest";
import { host, incomplete, PRESETS, serviceAt } from "./services";

test("every service is found again by its own address", () => {
  for (const preset of PRESETS) expect(serviceAt(`${preset.base_url}/`)?.name).toBe(preset.name);
});

test("a service is known once the user's own part is filled in", () => {
  expect(serviceAt("https://monentreprise.openai.azure.com/openai/v1")?.name).toBe("Azure OpenAI");
  expect(serviceAt("https://a.b.openai.azure.com/openai/v1")).toBeUndefined();
  expect(serviceAt("https://openrouter.ai.exemple.fr/api/v1")).toBeUndefined();
});

test("an address still holding a placeholder is unfinished", () => {
  expect(PRESETS.filter((preset) => incomplete(preset.base_url)).map((one) => one.name)).toEqual([
    "Azure OpenAI",
    "Cloudflare Workers AI",
  ]);
  expect(host("http://127.0.0.1:1234/v1")).toBe("127.0.0.1:1234");
  expect(host("http:/")).toBe("http:/");
});
