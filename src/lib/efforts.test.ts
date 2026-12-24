import { expect, test } from "vitest";
import { effortsOf, fitEffort } from "./efforts";
import { testConfig } from "./testConfig";
import type { ApiProbe, ApiProfile, Config } from "./types";

test("the levels offered are those of the model in use", () => {
  const config = (model: string): Config => ({
    ...testConfig,
    model: { provider: "api", active_profile: "p", profiles: [{ id: "p", model } as ApiProfile] },
  });
  const probes = {
    p: { efforts: { opus: ["low", "high", "max"], haiku: [] } } as unknown as ApiProbe,
  };
  expect(effortsOf(config("opus"), probes)).toEqual(["low", "high", "max"]);
  // It does not think: nothing to set.
  expect(effortsOf(config("haiku"), probes)).toEqual([]);
  // Not known: the usual ones.
  expect(effortsOf(config("maison"), probes)).toEqual(["none", "low", "medium", "high"]);
  expect(effortsOf(testConfig, probes)).toEqual(["none", "low", "medium", "high"]);
});

test("another model takes the closest level it has", () => {
  expect(fitEffort("max", ["none", "low", "medium", "high"])).toBe("high");
  expect(fitEffort("medium", ["none", "low", "high", "max"])).toBe("high");
  expect(fitEffort("none", ["low", "high"])).toBe("low");
  expect(fitEffort("medium", ["low", "medium"])).toBe("medium");
  expect(fitEffort("medium", [])).toBe("medium");
});
