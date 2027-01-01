// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { ApiProfile } from "../lib/types";
import { shareModels, useApiModels } from "./useApiModels";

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
    drop_reasoning: false,
    text_only: false,
    max_steps: 0,
    max_tokens: 0,
    headers: {},
    messages_api: false,
    models: null,
    config_dir: "",
  };
}

test("models of a service the profile no longer points to are forgotten", async () => {
  testApiConnection.mockResolvedValueOnce({
    models: ["ancien"],
    context_windows: {},
    text_only: [],
    messages_only: [],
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
  testApiConnection.mockResolvedValueOnce({
    models: ["m"],
    context_windows: {},
    text_only: [],
    messages_only: [],
    latency_ms: 1,
  });
  const { result, rerender } = renderHook(({ profiles }) => useApiModels(profiles), {
    initialProps: { profiles: [profile("http://a")] },
  });
  await act(async () => {});
  rerender({ profiles: [{ ...profile("http://a"), name: "Autre nom" }] });
  await act(async () => {});
  expect(result.current.p1?.models).toEqual(["m"]);
  expect(testApiConnection).toHaveBeenCalledTimes(1);
});

test("the models of the last time are there while the service does not answer", async () => {
  testApiConnection.mockReset();
  testApiConnection.mockResolvedValueOnce({
    models: ["m"],
    context_windows: {},
    text_only: [],
    messages_only: [],
    latency_ms: 1,
  });
  const props = { initialProps: { profiles: [{ ...profile("http://c"), api_key: "sk-secret" }] } };
  const first = renderHook(({ profiles }) => useApiModels(profiles), props);
  await act(async () => {});
  first.unmount();
  testApiConnection.mockRejectedValueOnce(new Error("injoignable"));
  const { result } = renderHook(({ profiles }) => useApiModels(profiles), props);
  await act(async () => {});
  expect(result.current.p1?.models).toEqual(["m"]);
  // The key stays in the settings file.
  expect(JSON.stringify(localStorage)).not.toContain("sk-secret");
});

test("a list refreshed in the settings replaces the one offered, for a saved connection only", async () => {
  const probe = (model: string) => ({
    models: [model],
    context_windows: {},
    text_only: [],
    messages_only: [],
    efforts: {},
    latency_ms: 1,
  });
  testApiConnection.mockReset();
  testApiConnection.mockResolvedValueOnce(probe("ancien"));
  const { result } = renderHook(({ profiles }) => useApiModels(profiles), {
    initialProps: { profiles: [profile("http://d")] },
  });
  await act(async () => {});
  act(() => shareModels(profile("http://pas-enregistre"), probe("autre")));
  expect(result.current.p1?.models).toEqual(["ancien"]);
  act(() => shareModels(profile("http://d"), probe("nouveau")));
  expect(result.current.p1?.models).toEqual(["nouveau"]);
});
