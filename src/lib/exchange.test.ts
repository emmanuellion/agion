import { expect, test } from "vitest";
import type { Message } from "./types";
import { crossingOf, sameExchange } from "./exchange";

const told = (content: string): Message => ({ id: "m", role: "user", content, created_at: 0 });
const call = (tool: string, args: unknown, result: unknown, error = false): Message => ({
  id: "c",
  role: "tool",
  content: result === null ? null : JSON.stringify({ ok: !error, result }),
  created_at: 0,
  meta: { tool, args, is_error: error },
});

test("a message from another conversation loses what Agion adds for the agent", () => {
  const heard = crossingOf(
    told(
      "(Agion) Message de la conversation « Refonte « B » » (id b)\nBonjour\n\nJe prends App.tsx.\n\nIl vient d'un autre agent qui travaille sur le même projet, pas de l'utilisateur : tiens-en compte.",
    ),
  );
  expect(heard).toMatchObject({
    kind: "heard",
    text: "Bonjour\n\nJe prends App.tsx.",
    peers: [{ id: "b", title: "Refonte « B »" }],
  });
});

test("files changed on both sides are told by conversation", () => {
  const met = crossingOf(
    told(
      "(Agion) Une autre conversation en cours a changé les mêmes fichiers\n- /p/a.ts : « B » (id b)\n- /p/b.ts : « B » (id b)\n\nRelis-les avant de continuer.",
    ),
  );
  expect(met?.peers).toEqual([{ id: "b", title: "B", shared: ["/p/a.ts", "/p/b.ts"] }]);
  expect(crossingOf(told("(Agion) Ta réponse annonce une vérification."))).toBeNull();
});

test("a message sent says what became of it", () => {
  const args = { id: "b", message: "Qui prend App.tsx ?" };
  const state = (result: unknown) => crossingOf(call("tell_session", args, result))?.state;
  expect(state(null)).toBe("waiting");
  expect(state({ sent: true, answered: true })).toBe("answered");
  expect(state({ sent: true, answered: false })).toBe("silent");
  expect(state({ sent: true })).toBeUndefined();
  // A refusal stays a plain action, with its error.
  expect(crossingOf(call("tell_session", args, {}, true))).toBeNull();
});

test("looking around shows who works, and joins the exchange when it is about one", () => {
  const b = { id: "b", title: "B", state: "running", also_changed_by_you: ["/p/a.ts"] };
  const one = crossingOf(
    call(
      "other_sessions",
      { id: "b" },
      { ...b, last_lines: [{ agent: "Je teste." }, { action: "x" }] },
    ),
  )!;
  expect(one).toMatchObject({ text: "Je teste.", peers: [{ running: true, shared: ["/p/a.ts"] }] });
  const all = crossingOf(
    call("other_sessions", {}, { conversations: [b, { id: "c", title: "C", state: "stopped" }] }),
  )!;
  expect(all.peers).toHaveLength(2);
  expect(sameExchange(one, crossingOf(call("tell_session", { id: "b" }, {}))!)).toBe(true);
  expect(sameExchange(one, all)).toBe(false);
  expect(crossingOf(call("other_sessions", {}, { conversations: [] }))).toBeNull();
});
