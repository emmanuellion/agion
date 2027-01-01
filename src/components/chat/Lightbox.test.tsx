// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import type { FilePreview } from "../../lib/types";
import { Lightbox, showPicture } from "./Lightbox";
import { LocalMedia } from "./Media";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const file = { name: "a.png", kind: "image", content: "data:image/png;base64,AA" } as FilePreview;

test("a picture of an answer opens over the window, not in the side panel", async () => {
  vi.spyOn(api, "previewFile").mockResolvedValue(file);
  const onOpenPath = vi.fn();
  render(
    <>
      <LocalMedia path="/ws/a.png" label="Capture" onOpenPath={onOpenPath} />
      <Lightbox />
    </>,
  );
  fireEvent.click(await screen.findByTitle("Agrandir"));
  const dialog = screen.getByRole("dialog", { name: "Capture" });
  expect(dialog.querySelector("img")?.getAttribute("src")).toBe(file.content);
  expect(onOpenPath).not.toHaveBeenCalled();

  // On the picture it stays; beside it, or with Escape, it closes.
  fireEvent.click(dialog.querySelector("img")!);
  expect(screen.queryByRole("dialog")).not.toBeNull();
  fireEvent.click(dialog.querySelector(".lightbox__stage")!);
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(screen.getByTitle("Agrandir"));
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a joined picture is read when shown, and says when it cannot be", async () => {
  const read = vi.spyOn(api, "previewFile").mockResolvedValue(file);
  render(<Lightbox />);
  act(() => showPicture({ path: "/ws/a.png", sessionId: "s", name: "a.png" }));
  await waitFor(() => expect(screen.getByAltText("a.png")).toBeTruthy());
  expect(read).toHaveBeenCalledWith("/ws/a.png", "s");

  read.mockRejectedValue("Fichier introuvable.");
  act(() => showPicture({ path: "/ws/b.png", sessionId: "s", name: "b.png" }));
  expect((await screen.findByRole("alert")).textContent).toBe("Fichier introuvable.");
});
