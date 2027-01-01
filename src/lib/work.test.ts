import { expect, test } from "vitest";
import type { BackupInfo, Message } from "./types";
import { changesIn, pagesOf, undoOf, workOf } from "./work";

let next = 0;
function call(tool: string, result: unknown, meta: Message["meta"] = {}): Message {
  next += 1;
  return {
    id: `m${next}`,
    role: "tool",
    content: JSON.stringify({ ok: true, result }),
    created_at: next,
    meta: { tool, risk: "write", ...meta },
  };
}

test("the work of a request is told once per file, as it is in the end", () => {
  const work = workOf([
    call("write_file", { path: "site\\index.html", created: true }),
    call("edit_file", { path: "site/index.html" }),
    call("edit_file", { path: "a.ts" }),
    call("write_file", { path: "essai.txt", created: true }),
    call("delete_path", { path: "essai.txt" }),
    call("delete_path", { path: "vieux.txt" }),
    call("move_path", { source: "b.txt", destination: "c.txt", copied: false }),
    call("apply_patch", { files: ["d.rs"] }),
    call("edit_file", { path: "raté.ts" }, { is_error: true }),
    call("make_dir", { path: "dossier", created: true }),
    call("update_plan", { items: [{ status: "done" }, { status: "pending" }] }),
  ]);
  expect(work?.files).toEqual([
    { path: "site/index.html", change: "created" },
    { path: "a.ts", change: "changed" },
    { path: "vieux.txt", change: "deleted" },
    { path: "b.txt", change: "deleted" },
    { path: "c.txt", change: "created" },
    { path: "d.rs", change: "changed" },
  ]);
  expect(work?.steps).toEqual({ done: 1, total: 2 });
  expect(workOf([call("run_command", { stdout: "ok" })])).toBeNull();
});

test("only the latest pictures of each page or document are kept", () => {
  const picture = (path: string) => [{ path }];
  const work = workOf([
    call("browse", { url: "http://localhost:5173/", previews: picture("1.png") }),
    call("inspect_artifact", { path: "a.docx", previews: picture("2.png") }),
    call("view_image", { path: "x.png", previews: picture("3.png") }),
    call("read_file", { text: "[image]", previews: picture("5.png") }),
    call("browse", { url: "http://localhost:5173/", previews: picture("4.png") }),
  ]);
  expect(work?.pictures.map((item) => item.path)).toEqual(["2.png", "4.png"]);
});

test("the page to show first is a site that runs, then the latest file", () => {
  const messages = [
    call("write_file", { path: "a.html", created: true }),
    call("write_file", { path: "b.html", created: true }),
    call("edit_file", { path: "a.html" }),
    call("write_file", { path: "gone.html", created: true }),
    call("delete_path", { path: "gone.html" }),
  ];
  expect(pagesOf(messages)).toEqual(["a.html", "b.html"]);
  const running = call("run_command", {
    output: "Local: http://0.0.0.0:5173/\nserveur prêt sur http://localhost:3000.",
    running: true,
  });
  expect(pagesOf([...messages, running])).toEqual([
    "http://localhost:3000/",
    "http://localhost:5173/",
    "a.html",
    "b.html",
  ]);
  const silent = { command: "python -m http.server 8123", running: true, output: "" };
  expect(pagesOf([call("run_command", silent)])).toEqual(["http://localhost:8123/"]);
  expect(pagesOf([call("run_command", { ...silent, running: false })])).toEqual([]);
  // Started by Claude Code's own Bash: Agion cannot show it.
  const foreign = { command: "npm run dev &", output: "http://localhost:5179/" };
  expect(pagesOf([call("run_command", foreign)])).toEqual([]);
  // An address found while reading a file is not a site of the agent.
  expect(pagesOf([call("read_file", { content: "http://localhost:8080" })])).toEqual([]);
  expect(changesIn([...messages, call("read_file", {}, { risk: "read" })])).toBe(5);
});

test("undoing a request takes its own file changes, never the commands or the others", () => {
  const entry = (id: string, at: number, rest: Partial<BackupInfo> = {}): BackupInfo => ({
    id,
    label: "écriture de fichier",
    created_at: at,
    restored: false,
    session: "s",
    command: false,
    undoable: true,
    paths: ["/ws/a.txt"],
    later: [],
    ...rest,
  });
  const all = [
    entry("avant", 5),
    entry("un", 10),
    entry("deux", 20),
    entry("commande", 15, { command: true, paths: ["/ws"] }),
    entry("autre", 12, { session: "t", paths: ["/ws/b.txt"] }),
    entry("après", 40),
  ];
  const undo = undoOf(all, "s", 10, 30);
  expect(undo.entries.map((item) => item.id)).toEqual(["deux", "un"]);
  expect(undo).toMatchObject({ partial: true, overwrites: true, done: false });
  // Alone on its files.
  expect(undoOf(all.slice(1, 3), "s", 10, 30)).toMatchObject({ partial: false, overwrites: false });
  const undone = [entry("un", 10, { restored: true })];
  expect(undoOf(undone, "s", 10, 30)).toMatchObject({ entries: [], done: true });
  expect(undoOf([], "s", 10, 30).done).toBe(false);
});
