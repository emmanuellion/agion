// @vitest-environment jsdom
import { afterEach, expect, test, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import { CacheMeter, countdown } from "./CacheMeter";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const meter = (props: Partial<Parameters<typeof CacheMeter>[0]>) => (
  <CacheMeter life={300_000} since={0} running={false} tokens={52_000} budget={null} {...props} />
);
const label = () => screen.getByRole("button").getAttribute("aria-label");

test("the countdown runs down to the expiry, and starts again with a run", () => {
  vi.useFakeTimers({ now: 1_000_000 });
  const { rerender } = render(meter({ since: 1_000_000 }));
  expect(label()).toContain("5:00");
  act(() => void vi.advanceTimersByTime(60_000));
  expect(label()).toContain("4:00");
  act(() => void vi.advanceTimersByTime(240_000));
  expect(label()).toContain("expiré");
  rerender(meter({ since: 1_000_000, running: true }));
  expect(label()).toContain("actif");
  rerender(meter({ since: 1_300_000 }));
  expect(label()).toContain("5:00");
});

test("nothing for a local model, nor before the first answer", () => {
  const { container, rerender } = render(meter({ life: null, since: 5 }));
  expect(container.firstChild).toBeNull();
  rerender(meter({}));
  expect(container.firstChild).toBeNull();
});

test("past an hour, the seconds are left out", () => {
  expect(countdown(23 * 3_600_000 + 240_000)).toBe("23 h 04");
  expect(countdown(3_600_000)).toBe("60:00");
});
