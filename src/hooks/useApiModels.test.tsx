// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { ApiProfile } from "../lib/types";
import { useApiModels } from "./useApiModels";

const testApiConnection = vi.fn();
vi.mock("../lib/api", () => ({
  api: { testApiConnection: (...args: unknown[]) => testApiConnection(...args) },
}));

function profile(base_url: string): ApiProfile {
  return {
    id: "p1",
    name: "Service",
    base_url,
    api_key: "",
    model: "",
    context_window: 0,
    keep_reasoning: false,
    vision: false,
    max_steps: 0,
    max_tokens: 0,
    headers: {},
  };
}

test("models of a service the profile no longer points to are forgotten", async () => {
  testApiConnection.mockResolvedValueOnce({
    models: ["ancien"],
    context_windows: {},
    latency_ms: 1,
  });
  const { result, rerender } = renderHook(({ profiles }) => useApiModels(profiles), {
    initialProps: { profiles: [profile("http://a")] },
  });
  await act(async () => {});
  expect(result.current.p1?.models).toEqual(["ancien"]);

  testApiConnection.mockRejectedValueOnce(new Error("injoignable"));
  rerender({ profiles: [profile("http://b")] });
  await act(async () => {});
  expect(result.current).toEqual({});
});

test("renaming a profile keeps its models without asking again", async () => {
  testApiConnection.mockReset();
  testApiConnection.mockResolvedValueOnce({ models: ["m"], context_windows: {}, latency_ms: 1 });
  const { result, rerender } = renderHook(({ profiles }) => useApiModels(profiles), {
    initialProps: { profiles: [profile("http://a")] },
  });
  await act(async () => {});
  rerender({ profiles: [{ ...profile("http://a"), name: "Autre nom" }] });
  await act(async () => {});
  expect(result.current.p1?.models).toEqual(["m"]);
  expect(testApiConnection).toHaveBeenCalledTimes(1);
});
