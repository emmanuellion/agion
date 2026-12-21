import { expect, test } from "vitest";
import type { Config } from "./types";
import { serverActionAfterSave } from "./serverAction";

const config = (model_path: string | null, ctx = 8192) =>
  ({ model_path, server: { ctx, gpu_layers: 0 } }) as unknown as Config;
const before = config("/m/olala.gguf");

test("a server that is not running needs nothing", () => {
  expect(serverActionAfterSave(before, config("/m/autre.gguf"), "stopped")).toBe("none");
  expect(serverActionAfterSave(before, config("/m/autre.gguf"), undefined)).toBe("none");
  expect(serverActionAfterSave(before, config(null), "stopped")).toBe("none");
  expect(serverActionAfterSave(before, config(null), "error")).toBe("none");
});

test("a running server restarts when its model or its options changed", () => {
  expect(serverActionAfterSave(before, config("/m/olala.gguf"), "running")).toBe("none");
  expect(serverActionAfterSave(before, config("/m/autre.gguf"), "running")).toBe("restart");
  expect(serverActionAfterSave(before, config("/m/olala.gguf", 16384), "running")).toBe("restart");
  // Read while it runs, not when it starts: no restart for these two.
  const live = {
    ...before,
    server: {
      ...before.server,
      auto_start: false,
      idle_unload_minutes: 15,
      max_steps: 30,
      max_tokens: 2048,
    },
  } as unknown as Config;
  expect(serverActionAfterSave(before, live, "running")).toBe("none");
  // Still loading: the change is picked up by a later start, not by a restart now.
  expect(serverActionAfterSave(before, config("/m/autre.gguf"), "starting")).toBe("none");
});

test("taking the model away stops the server, running or still loading", () => {
  expect(serverActionAfterSave(before, config(null), "running")).toBe("stop");
  expect(serverActionAfterSave(before, config(null), "starting")).toBe("stop");
});
