// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { FilesPanel } from "./FilesPanel";

vi.mock("../../lib/api", () => ({
  api: {
    changedFiles: async () => [{ path: "a.ts", at: 1 }],
    workspaceTree: async () => [
      { name: "a.ts", path: "a.ts", is_dir: false },
      { name: "b.ts", path: "b.ts", is_dir: false },
    ],
    fileStamp: async () => "1",
    fileBefore: async () => "const a = 1;\n",
    previewFile: async (path: string) => ({
      name: path,
      kind: "text",
      content: "const a = 2;\n",
      truncated: false,
    }),
  },
  errorMessage: String,
}));

afterEach(cleanup);

test("a file opens beside the tree, with what the conversation changed in it", async () => {
  render(
    <FilesPanel
      sessionId="s"
      workspace="C:/projet"
      opened={null}
      onClose={() => {}}
      onOpenPath={() => {}}
      onUndo={() => {}}
      onAnnotate={() => {}}
    />,
  );
  fireEvent.click(await screen.findByRole("button", { name: /a\.ts/ }));
  const code = await screen.findByRole("group", { name: "Contenu de a.ts" });
  expect(code.querySelector(".is-added")?.textContent).toContain("const a = 2;");
  expect(code.querySelector(".is-removed")?.textContent).toContain("const a = 1;");
  expect(code.querySelector(".hljs-keyword")).toBeTruthy();
  // The tree stays, and says which file is open.
  expect(screen.getByRole("button", { name: /a\.ts/ }).getAttribute("aria-current")).toBe("true");
  expect(screen.getByRole("button", { name: /b\.ts/ })).toBeTruthy();
});

test("a remark on a changed line goes to the agent, and survives closing the panel", async () => {
  const onAnnotate = vi.fn();
  const panel = (
    <FilesPanel
      sessionId="remarks"
      workspace="C:/projet"
      opened={{ path: "a.ts" }}
      onClose={() => {}}
      onOpenPath={() => {}}
      onUndo={() => {}}
      onAnnotate={onAnnotate}
    />
  );
  const { unmount } = render(panel);
  fireEvent.click(await screen.findByRole("button", { name: /remarque sur la ligne 1/ }));
  const box = screen.getByRole("textbox", { name: "Remarque" });
  fireEvent.change(box, { target: { value: "Garde 1" } });
  fireEvent.keyDown(box, { key: "Enter" });
  unmount();

  render(panel);
  expect(await screen.findByText("Garde 1")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Envoyer à l'agent" }));
  expect(onAnnotate.mock.calls[0][0]).toContain("**a.ts**, ligne 1 :");
  expect(onAnnotate.mock.calls[0][0]).toContain("Garde 1");
  expect(screen.queryByText("Garde 1")).toBeNull();
});
