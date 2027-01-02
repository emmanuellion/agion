// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Message, Proof } from "../../lib/types";
import { createLiveFeed } from "../../lib/liveFeed";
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

/** An answer being written, as it stands. */
const written = (reasoning: string, content: string) => {
  const feed = createLiveFeed();
  feed.write("s", { reasoning, content });
  return feed;
};
const nothing = createLiveFeed();

const thread = (reasoning: string, content = "", activity: string | null = null) => (
  <Thread
    sessionId="s"
    messages={[]}
    live={written(reasoning, content)}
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

test("the word shown while waiting changes, gives way to a real activity, and stays under the text", () => {
  const { rerender } = render(thread(""));
  for (let turn = 0; turn < 20; turn++) {
    const before = word();
    expect(before).toBeTruthy();
    act(() => void vi.advanceTimersByTime(4000));
    expect(word()).not.toBe(before);
  }
  rerender(thread("", "", "Recharge le model local"));
  expect(word()).toBe("Recharge le model local");
  // Its text may be finished while it prepares a long file.
  rerender(thread("", "Bonjour"));
  expect(word()).toBeTruthy();
  expect(screen.getByRole("img", { name: "L'agent travaille" })).toBeTruthy();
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

test("the thread follows the answer, until the slightest scroll up", () => {
  const { rerender } = render(thread("", "a"));
  const box = document.querySelector<HTMLElement>(".thread")!;
  let height = 1000;
  let top = 0;
  Object.defineProperty(box, "scrollHeight", { get: () => height });
  Object.defineProperty(box, "clientHeight", { value: 400 });
  Object.defineProperty(box, "scrollTop", {
    get: () => top,
    set: (to: number) => (top = Math.max(0, Math.min(to, height - 400))),
  });
  const write = (text: string) => {
    height += 100;
    rerender(thread("", text));
  };
  const scrollTo = (to: number) => {
    top = to;
    fireEvent.scroll(box);
  };
  write("a b");
  expect(top).toBe(700);

  // A few pixels are enough, and text coming in no longer moves what is read.
  scrollTo(695);
  write("a b c");
  expect(top).toBe(695);

  // Back at the end, it follows again.
  scrollTo(800);
  write("a b c d");
  expect(top).toBe(900);

  // The wheel counts before its scroll: text may come in between the two.
  fireEvent.wheel(box, { deltaY: 5 });
  write("a b c d e");
  expect(top).toBe(1000);
  fireEvent.wheel(box, { deltaY: -5 });
  write("a b c d e f");
  expect(top).toBe(1000);
});

test("a message of the user can be gone back to, once the agent has stopped", () => {
  const onRewind = vi.fn();
  const message = { id: "m", role: "user" as const, content: "Bonjour", created_at: 1 };
  const at = (running: boolean) => (
    <Thread
      {...thread("").props}
      messages={[message]}
      live={nothing}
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

test("a request left without its answer can be asked again, once its error is gone", () => {
  const onRegenerate = vi.fn();
  const message = (id: string, role: "user" | "assistant" | "tool", more = {}) => ({
    id,
    role,
    content: id,
    created_at: 1,
    ...more,
  });
  const at = (messages: ReturnType<typeof message>[], more = {}) => (
    <Thread
      {...thread("").props}
      messages={messages as never}
      live={nothing}
      running={false}
      onRewind={() => {}}
      onRegenerate={onRegenerate}
      {...more}
    />
  );
  const button = (name: string) => screen.queryByRole("button", { name });
  const failed = [message("un", "user"), message("deux", "assistant"), message("trois", "user")];

  const { rerender } = render(at(failed));
  fireEvent.click(button("Renvoyer")!);
  expect(onRegenerate).toHaveBeenCalledOnce();
  // It would not redo the answer it is under, but the one that never came.
  expect(button("Refaire la réponse")).toBeNull();

  rerender(at(failed, { running: true }));
  expect(button("Renvoyer")).toBeNull();
  rerender(at(failed, { error: "panne" }));
  expect(button("Renvoyer")).toBeNull();
  expect(button("Relancer")).toBeTruthy();

  // Broken off between two steps: nothing to send again, the work goes on.
  const call = { tool_calls: [{ id: "c", function: { name: "read_file", arguments: "{}" } }] };
  const steps = [message("quatre", "assistant", call), message("cinq", "tool")];
  rerender(at([...failed, ...steps]));
  expect(button("Renvoyer")).toBeNull();
  expect(button("Refaire la réponse")).toBeNull();
  fireEvent.click(button("Relancer")!);
  expect(onRegenerate).toHaveBeenCalledTimes(2);

  rerender(at([...failed, ...steps, message("six", "assistant")]));
  expect(button("Renvoyer") ?? button("Relancer")).toBeNull();
  expect(button("Refaire la réponse")).toBeTruthy();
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
      live={nothing}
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
  render(<Thread {...thread("").props} messages={[answer]} live={nothing} running={false} />);
  fireEvent.click(screen.getByRole("button", { name: "Lire à voix haute" }));
  expect(screen.getByRole("button", { name: "Aucune voix française installée" })).toBeTruthy();
  act(() => void vi.advanceTimersByTime(3000));

  // In the app, a missing voice opens a window that leads to the settings.
  cleanup();
  const onVoiceNeed = vi.fn();
  const props = { ...thread("").props, messages: [answer], live: nothing, running: false };
  render(<Thread {...props} onVoiceNeed={onVoiceNeed} />);
  fireEvent.click(screen.getByRole("button", { name: "Lire à voix haute" }));
  expect(onVoiceNeed).toHaveBeenCalledWith("voice");

  speech.getVoices.mockReturnValue([
    { voiceURI: "t", name: "Thomas", lang: "fr-FR", localService: true, default: true },
  ]);
  fireEvent.click(screen.getByRole("button", { name: "Lire à voix haute" }));
  expect(speech.speak).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "Arrêter la lecture" }));
  expect(speech.cancel).toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "Lire à voix haute" })).toBeTruthy();
});

test("under an answer, only the checks the journal does not show", () => {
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
  render(<Thread {...thread("").props} messages={[answer]} live={nothing} running={false} />);
  const lines = [
    ...screen.getByRole("list", { name: "Ce que le journal ne montre pas" }).children,
  ] as HTMLElement[];
  // The check that holds says nothing.
  expect(lines).toHaveLength(3);
  expect(lines[0].textContent).toContain("aucune commande de ce type n'a été lancée");
  expect(lines[0].textContent).toContain("« Le build passe. »");
  expect(lines[1].textContent).toContain("eslint date d'avant la modification de a.ts");
  expect(lines[2].textContent).toContain("52 : ce nombre n'apparaît dans aucun résultat");
});

test("a thread that changes size while a message leaves still follows the answer", () => {
  const { rerender } = render(thread("", "a"));
  const box = document.querySelector<HTMLElement>(".thread")!;
  let height = 1000;
  let top = 0;
  Object.defineProperty(box, "scrollHeight", { get: () => height });
  Object.defineProperty(box, "clientHeight", { value: 400 });
  Object.defineProperty(box, "scrollTop", {
    get: () => top,
    set: (to: number) => (top = Math.max(0, Math.min(to, height - 400))),
  });
  rerender(thread("", "a b"));
  expect(top).toBe(600);
  // Shorter for an instant, which pulls the text up, then longer again.
  top = 500;
  height = 1100;
  fireEvent.scroll(box);
  expect(top).toBe(700);
  height = 1200;
  rerender(thread("", "a b c"));
  expect(top).toBe(800);
});

test("a message that called a skill shows it, and one that only names it does not", () => {
  const message = (id: string, content: string, meta?: object) => ({
    id,
    role: "user" as const,
    content,
    created_at: 1,
    meta,
  });
  render(
    <Thread
      sessionId="s"
      messages={[
        message("1", "/approfondir-prompt mon idée", {
          skill_name: "Approfondir",
          skill_call: [0, 19],
        }),
        message("3", "Avec /pdf, lis ça", { skill_name: "PDF", skill_call: [5, 9] }),
        message("2", "/inconnu mon idée"),
      ]}
      live={nothing}
      running={false}
      activity={null}
      error={null}
      empty={null}
      onOpenPath={() => {}}
      onRegenerate={() => {}}
      onDismissError={() => {}}
    />,
  );
  const calls = [...document.querySelectorAll(".bubble__call")].map((item) => item.textContent);
  expect(calls).toEqual(["/approfondir-prompt", "/pdf"]);
  expect(document.querySelector(".bubble")?.textContent).toBe("/approfondir-prompt mon idée");
  expect(screen.getByText("Skill « Approfondir » transmis à l'agent")).toBeTruthy();
});

test("what passes between two conversations is one exchange, and a message waits for its answer", () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true }));
  const tell = (id: string, content: string | null): Message => ({
    id,
    role: "tool",
    content,
    created_at: 0,
    meta: { tool: "tell_session", args: { id: "b", message: "Qui prend App.tsx ?" } },
  });
  const open = vi.fn();
  const at = (messages: Message[], calling: Message | null) => (
    <Thread
      sessionId="s"
      messages={messages}
      live={nothing}
      running
      activity={null}
      calling={calling}
      titleOf={(id) => (id === "b" ? "Refonte" : undefined)}
      onOpenSession={open}
      error={null}
      empty={null}
      onOpenPath={() => {}}
      onRegenerate={() => {}}
      onDismissError={() => {}}
    />
  );
  const { rerender } = render(at([], tell("call", null)));
  expect(screen.getByRole("button", { name: "Attend la réponse de Refonte" })).toBeTruthy();

  const heard: Message = {
    id: "h",
    role: "user",
    content: "(Agion) Message de la conversation « Refonte » (id b)\nMoi.",
    created_at: 0,
  };
  rerender(at([tell("t", '{"ok":true,"result":{"sent":true,"answered":true}}'), heard], null));
  expect(screen.getAllByRole("region", { name: "Échange entre conversations" })).toHaveLength(1);
  expect(screen.getByRole("button", { name: /^Message à Refonte\s*réponse reçue$/ })).toBeTruthy();
  // Folded like any action: the words come with a click.
  expect(screen.queryByText("Moi.")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Message de Refonte" }));
  expect(screen.getByText("Moi.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Ouvrir la conversation" }));
  expect(open).toHaveBeenCalledWith("b");
});
