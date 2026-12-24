// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Topbar } from "./Topbar";

afterEach(cleanup);

function show(change: Partial<Parameters<typeof Topbar>[0]> = {}) {
  const props = {
    title: "Site",
    renameDisabled: false,
    onRename: vi.fn(),
    panel: null,
    onPanel: vi.fn(),
    onTerminal: vi.fn(),
    progress: null,
    workspace: "/ws",
    workspaces: ["/ws", "/projets/boutique"],
    onWorkspaceChange: vi.fn(),
    onPickWorkspace: vi.fn(),
    onWorktree: vi.fn(),
    ...(change as object),
  };
  render(<Topbar {...props} />);
  return props;
}
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

test("the title is renamed with Enter, and Escape leaves it", () => {
  const { onRename } = show();
  const rename = (value: string, key: string) => {
    click("Site");
    const field = screen.getByLabelText("Titre de la conversation");
    fireEvent.change(field, { target: { value } });
    fireEvent.keyDown(field, { key });
  };
  rename("Autre", "Escape");
  expect(onRename).not.toHaveBeenCalled();
  rename(" Boutique ", "Enter");
  expect(onRename).toHaveBeenCalledWith("Boutique");
});

test("the panels and the terminal open and close from the bar", () => {
  const { onPanel, onTerminal } = show({ panel: "files" });
  click("Fichiers du workspace");
  click("Pull requests");
  expect(onPanel.mock.calls).toEqual([[null], ["pulls"]]);
  click("Terminal");
  expect(onTerminal).toHaveBeenCalledOnce();
});

test("the folder menu holds the other folders and the git copy", () => {
  const { onWorkspaceChange, onWorktree } = show();
  fireEvent.click(screen.getByTitle("Dossier de travail"));
  click("Travailler dans une copie git");
  expect(onWorktree).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByTitle("Dossier de travail"));
  fireEvent.click(screen.getByText("boutique"));
  expect(onWorkspaceChange).toHaveBeenCalledWith("/projets/boutique");
});

test("a free talk has neither folder nor pull requests", () => {
  show({ chat: true });
  expect(screen.getByText("Discussion")).toBeTruthy();
  expect(screen.queryByTitle("Dossier de travail")).toBeNull();
  expect(screen.queryByRole("button", { name: "Pull requests" })).toBeNull();
});
