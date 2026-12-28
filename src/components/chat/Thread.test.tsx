// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Proof } from "../../lib/types";
import { Thread } from "./Thread";

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const thread = (reasoning: string, content = "", activity: string | null = null) => (
  <Thread
    sessionId="s"
    messages={[]}
    live={{ reasoning, content }}
    running
    activity={activity}
    error={null}
    empty={null}
    onOpenPath={() => {}}
    onRegenerate={() => {}}
    onDismissError={() => {}}
  />
);
const word = () => document.querySelector(".activity__text")?.textContent;

test("the word shown while waiting changes, and gives way to a real activity or the answer", () => {
  const { rerender } = render(thread(""));
  for (let turn = 0; turn < 20; turn++) {
    const before = word();
    expect(before).toBeTruthy();
    act(() => void vi.advanceTimersByTime(4000));
    expect(word()).not.toBe(before);
  }
  rerender(thread("", "", "Recharge le model local"));
  expect(word()).toBe("Recharge le model local");
  rerender(thread("", "Bonjour"));
  expect(word()).toBeUndefined();
});

test("the reasoning follows what is being written, until the user scrolls up", () => {
  const { rerender } = render(thread("un"));
  const box = screen.getByText("un");
  let height = 1000;
  Object.defineProperty(box, "scrollHeight", { get: () => height });
  Object.defineProperty(box, "clientHeight", { value: 260 });
  rerender(thread("un deux"));
  expect(box.scrollTop).toBe(1000);

  box.scrollTop = 100;
  fireEvent.scroll(box);
  height = 1200;
  rerender(thread("un deux trois"));
  expect(box.scrollTop).toBe(100);

  box.scrollTop = 940;
  fireEvent.scroll(box);
  height = 1400;
  rerender(thread("un deux trois quatre"));
  expect(box.scrollTop).toBe(1400);
});

test("a message of the user can be gone back to, once the agent has stopped", () => {
  const onRewind = vi.fn();
  const message = { id: "m", role: "user" as const, content: "Bonjour", created_at: 1 };
  const at = (running: boolean) => (
    <Thread
      {...thread("").props}
      messages={[message]}
      live={null}
      running={running}
      onRewind={onRewind}
    />
  );
  const { rerender } = render(at(true));
  expect(screen.queryByRole("button", { name: "Revenir ici" })).toBeNull();
  rerender(at(false));
  fireEvent.click(screen.getByRole("button", { name: "Revenir ici" }));
  expect(onRewind).toHaveBeenCalledWith(message);
});

test("a long conversation shows its end, and the messages before it when asked", () => {
  const messages = Array.from({ length: 200 }, (_, index) => ({
    id: `m${index}`,
    role: "user" as const,
    content: `message ${index}`,
    created_at: 0,
  }));
  const at = (sessionId: string, count: number) => (
    <Thread {...thread("").props} sessionId={sessionId} messages={messages.slice(0, count)} />
  );
  const { rerender } = render(at("a", 200));
  expect(screen.getByText("message 199")).toBeTruthy();
  expect(screen.queryByText("message 119")).toBeNull();

  const earlier = () => fireEvent.click(screen.getByText("Messages précédents"));
  earlier();
  expect(screen.getByText("message 40")).toBeTruthy();
  expect(screen.queryByText("message 39")).toBeNull();
  earlier();
  expect(screen.getByText("message 0")).toBeTruthy();
  expect(screen.queryByText("Messages précédents")).toBeNull();

  // Another conversation starts at its own end; a short one shows whole.
  rerender(at("b", 200));
  expect(screen.queryByText("message 119")).toBeNull();
  rerender(at("b", 10));
  expect(screen.getByText("message 0")).toBeTruthy();
});

test("a note stays where it was asked for, after what the request before it gave", () => {
  const message = (id: string, role: "user" | "assistant", created_at: number) => ({
    id,
    role,
    content: id,
    created_at,
  });
  const show = (messages: ReturnType<typeof message>[]) => (
    <Thread
      sessionId="s"
      messages={messages as never}
      live={null}
      running={false}
      activity={null}
      error={null}
      empty={null}
      note={{ at: 15, content: <p>usage</p> }}
      onOpenPath={() => {}}
      onRegenerate={() => {}}
      onDismissError={() => {}}
    />
  );
  const before = [message("un", "user", 1), message("deux", "assistant", 10)];
  const { rerender } = render(show(before));
  const text = () => document.querySelector(".thread__column")!.textContent!;
  expect(text()).toMatch(/un.*deux.*usage/);
  rerender(show([...before, message("trois", "user", 20)]));
  expect(text()).toMatch(/un.*deux.*usage.*trois/);
});

test("an answer is read aloud, then stopped, and says when it cannot be", () => {
  const speech = { getVoices: vi.fn(() => [] as object[]), speak: vi.fn(), cancel: vi.fn() };
  vi.stubGlobal("speechSynthesis", speech);
  vi.stubGlobal("SpeechSynthesisUtterance", class {});
  const answer = { id: "a", role: "assistant" as const, content: "C'est **fait**.", created_at: 1 };
  render(<Thread {...thread("").props} messages={[answer]} live={null} running={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Lire à voix haute" }));
  expect(screen.getByRole("button", { name: "Aucune voix française installée" })).toBeTruthy();
  act(() => void vi.advanceTimersByTime(3000));

  speech.getVoices.mockReturnValue([
    { voiceURI: "t", name: "Thomas", lang: "fr-FR", localService: true, default: true },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Lire à voix haute" }));
  expect(speech.speak).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Arrêter la lecture" }));
  expect(speech.cancel).toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "Lire à voix haute" })).toBeTruthy();
});

test("under an answer, what the journal shows of the checks it claims", () => {
  const answer = {
    id: "a",
    role: "assistant" as const,
    content: "Fait.",
    created_at: 1,
    meta: {
      proofs: [
        { kind: "tests", state: "held", claim: "41 tests", command: "npm test", said: "41 passed" },
        { kind: "build", state: "missing", claim: "Le build passe." },
        {
          kind: "analysis",
          state: "stale",
          claim: "Lint propre.",
          command: "eslint",
          changed: ["a.ts"],
        },
        { kind: "tests", state: "held", claim: "52", command: "jest", unseen: ["52"] },
      ] as Proof[],
    },
  };
  render(<Thread {...thread("").props} messages={[answer]} live={null} running={false} />);
  const lines = [
    ...screen.getByRole("list", { name: "Ce que montre le journal" }).children,
  ] as HTMLElement[];
  expect(lines.map((line) => line.classList.contains("is-doubt"))).toEqual([
    false,
    true,
    true,
    true,
  ]);
  expect(lines[0].textContent).toBe(
    "Tests : npm test a réussi, et rien n'a changé depuis41 passed",
  );
  expect(lines[1].textContent).toContain("aucune commande de ce type n'a été lancée");
  expect(lines[1].textContent).toContain("« Le build passe. »");
  expect(lines[2].textContent).toContain("eslint date d'avant la modification de a.ts");
  expect(lines[3].textContent).toContain("52 : ce nombre n'apparaît dans aucun résultat");
});
