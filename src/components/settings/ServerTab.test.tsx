// @vitest-environment jsdom
import { useState } from "react";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "../../lib/api";
import { testConfig } from "../../lib/testConfig";
import type { Config, PassageStatus, SyncRoom, SyncStatus } from "../../lib/types";
import { ServerTab } from "./ServerTab";

const GB = 1024 ** 3;
const sessions = [
  { id: "a", title: "Conversation A" },
  { id: "b", title: "Conversation B" },
];

const IDLE: SyncStatus = { phase: "idle", last: Date.now() - 60_000, error: null, waiting: 0 };
const SAFE_KEY = { found: true, encrypted: true, in_agent: false, in_keychain: false };
const CLOSED: PassageStatus = { open: null, key: SAFE_KEY };
const EMPTY_ROOM: SyncRoom = { used: 0, free: 4 * GB, total: 4 * GB, sessions: [], trash: [] };
const ROOM: SyncRoom = {
  used: 2 * GB,
  free: 2 * GB,
  total: 4 * GB,
  sessions: [
    { id: "s1", title: "Petite conversation", size: GB / 2, device: "Mon Mac", at: Date.now() },
    { id: "s2", title: "Grosse conversation", size: GB, device: "Mon Mac", at: Date.now() },
  ],
  trash: [
    {
      id: "t1",
      title: "Conversation supprimée",
      size: GB / 4,
      device: "Autre ordinateur",
      at: Date.now(),
    },
  ],
};

const handlers: Record<string, (event: { payload: unknown }) => void> = {};
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, callback: (event: { payload: unknown }) => void) => {
    handlers[name] = callback;
    return () => {
      delete handlers[name];
    };
  }),
}));

vi.mock("../../lib/api", () => ({
  api: {
    syncStatus: vi.fn(),
    syncKey: vi.fn(),
    syncTest: vi.fn(),
    syncNow: vi.fn(),
    syncForget: vi.fn(),
    syncRoom: vi.fn(),
    syncRestore: vi.fn(),
    getPassage: vi.fn(),
    openPassage: vi.fn(),
    closePassage: vi.fn(),
  },
  errorMessage: (cause: unknown) => (cause instanceof Error ? cause.message : String(cause)),
}));

const mocked = {
  syncStatus: vi.mocked(api.syncStatus),
  syncKey: vi.mocked(api.syncKey),
  syncTest: vi.mocked(api.syncTest),
  syncNow: vi.mocked(api.syncNow),
  syncRoom: vi.mocked(api.syncRoom),
  syncRestore: vi.mocked(api.syncRestore),
  getPassage: vi.mocked(api.getPassage),
  openPassage: vi.mocked(api.openPassage),
  closePassage: vi.mocked(api.closePassage),
};

const PASSAGE = { host: "vps.example", key: "/home/me/.ssh/agion-key" };

function open(enabled = true, currentId: string | null = "a", passage = PASSAGE) {
  function Host() {
    const [start] = useState<Config>({
      ...testConfig,
      sync: {
        enabled,
        host: "vps.example",
        port: 22,
        user: "agion-sync",
        folder: "sessions",
        device: "Mon Mac",
      },
      passage,
    });
    const [config, setConfig] = useState(start);
    return (
      <ServerTab
        draft={config}
        update={setConfig}
        saved={start}
        sessions={sessions}
        currentId={currentId}
      />
    );
  }
  render(<Host />);
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

beforeEach(() => {
  for (const key of Object.keys(handlers)) delete handlers[key];
  vi.clearAllMocks();
  mocked.syncStatus.mockResolvedValue(IDLE);
  mocked.syncKey.mockResolvedValue("ssh-ed25519 AAAA cle");
  mocked.syncTest.mockResolvedValue({
    ok: true,
    error: null,
    fingerprint: "SHA256:abc",
    free: 3 * GB,
    total: 4 * GB,
  });
  mocked.syncNow.mockResolvedValue(IDLE);
  mocked.syncRoom.mockResolvedValue(ROOM);
  mocked.syncRestore.mockResolvedValue(ROOM);
  mocked.getPassage.mockResolvedValue(CLOSED);
  mocked.openPassage.mockResolvedValue({
    open: { session_id: "a", until: Date.now() + 60 * 60_000 },
    key: SAFE_KEY,
  });
  mocked.closePassage.mockResolvedValue(CLOSED);
});
afterEach(cleanup);

test("disabled: it says so, and the room on the server is not asked for", async () => {
  mocked.syncStatus.mockResolvedValue({ phase: "off", last: null, error: null, waiting: 0 });
  open(false);
  await screen.findByText(/Désactivée\. Tes conversations restent/);
  await waitFor(() => expect(mocked.syncStatus).toHaveBeenCalled());
  expect(mocked.syncRoom).not.toHaveBeenCalled();
  expect(screen.getByText(/Active la synchronisation pour voir l'espace/)).toBeTruthy();
});

test("the line that sets up the server holds the key of this computer", async () => {
  open();
  const line = await screen.findByText(/^curl /);
  expect(line.textContent).toBe(
    "curl -fsSL https://raw.githubusercontent.com/emmanuellion/agion/main/scripts/vps/installer.sh | sudo bash -s -- 'ssh-ed25519 AAAA cle'",
  );
});

test("a successful test shows the fingerprint and the free space, with the settings on screen", async () => {
  open();
  const host = screen.getByLabelText(/L'adresse de ton serveur/);
  fireEvent.change(host, { target: { value: "autre.example" } });
  click("Tester la connexion");
  await screen.findByText(/Connexion réussie\. Empreinte du serveur : SHA256:abc/);
  expect(screen.getByText(/Espace libre : 3 Go sur 4 Go/)).toBeTruthy();
  expect(mocked.syncTest).toHaveBeenCalledWith(expect.objectContaining({ host: "autre.example" }));
});

test("a failed test shows its error", async () => {
  mocked.syncTest.mockResolvedValue({
    ok: false,
    error: "Serveur injoignable",
    fingerprint: null,
    free: 0,
    total: 0,
  });
  open();
  click("Tester la connexion");
  await screen.findByText("Serveur injoignable");
  expect(screen.getByRole("alert").textContent).toContain("Serveur injoignable");
});

test("offline: it says Agion works normally and will send later, with the waiting count", async () => {
  mocked.syncStatus.mockResolvedValue({
    phase: "offline",
    last: null,
    error: null,
    waiting: 3,
  });
  open();
  await screen.findByText(/Agion marche normalement et enverra plus tard/);
  expect(screen.getByText(/En attente : 3 conversations/)).toBeTruthy();
});

test("an empty room on the server is said", async () => {
  mocked.syncRoom.mockResolvedValue(EMPTY_ROOM);
  open();
  await screen.findByText("Aucune conversation sur le serveur pour le moment.");
});

test("the biggest conversation comes first, and a trashed one can be restored", async () => {
  open();
  await screen.findByText("Grosse conversation");
  const items = screen.getAllByRole("listitem");
  expect(items[0].textContent).toContain("Grosse conversation");
  mocked.syncRestore.mockResolvedValue({
    ...ROOM,
    sessions: [...ROOM.sessions, ROOM.trash[0]],
    trash: [],
  });
  click("Restaurer Conversation supprimée");
  await waitFor(() => expect(mocked.syncRestore).toHaveBeenCalledWith("t1"));
  await waitFor(() =>
    expect(screen.queryByRole("button", { name: "Restaurer Conversation supprimée" })).toBeNull(),
  );
});

test("a closed passage with a dangerous key warns, with what to do for each case", async () => {
  mocked.getPassage.mockResolvedValue({
    open: null,
    key: { found: true, encrypted: false, in_agent: true, in_keychain: true },
  });
  open();
  await screen.findByText("Cette clé ouvre le serveur même quand le pont est fermé.");
  expect(screen.getByText(/ssh-keygen -p -f \/home\/me\/\.ssh\/agion-key/)).toBeTruthy();
  expect(screen.getByText(/ssh-add -d \/home\/me\/\.ssh\/agion-key/)).toBeTruthy();
  expect(
    screen.getByText(/UseKeychain yes.*AddKeysToAgent yes.*ssh-add --apple-use-keychain -d/),
  ).toBeTruthy();
});

test("opening the passage clears the passphrase right away, on success", async () => {
  open();
  const field = await screen.findByLabelText(/Phrase de passe/);
  fireEvent.change(field, { target: { value: "ma phrase" } });
  click("Ouvrir le pont");
  await screen.findByText(/Temps restant/);
  expect(mocked.openPassage).toHaveBeenCalledWith("a", 60, "ma phrase");
  expect((field as HTMLInputElement).value).toBe("");
  expect(screen.getByRole("button", { name: "Fermer le pont" })).toBeTruthy();
});

test("opening the passage clears the passphrase right away, on failure too", async () => {
  mocked.openPassage.mockRejectedValue(new Error("mauvaise phrase de passe"));
  open();
  const field = await screen.findByLabelText(/Phrase de passe/);
  fireEvent.change(field, { target: { value: "ma phrase" } });
  click("Ouvrir le pont");
  await screen.findByText("mauvaise phrase de passe");
  expect((field as HTMLInputElement).value).toBe("");
  expect(screen.getByRole("button", { name: "Ouvrir le pont" })).toBeTruthy();
});

test("an open passage closes in one click, and a live event can reopen the form", async () => {
  mocked.getPassage.mockResolvedValue({
    open: { session_id: "a", until: Date.now() + 30 * 60_000 },
    key: SAFE_KEY,
  });
  open();
  await screen.findByText(/Pont ouvert pour la conversation/);
  click("Fermer le pont");
  await screen.findByRole("button", { name: "Ouvrir le pont" });
  expect(mocked.closePassage).toHaveBeenCalledOnce();
  // A backend event drives the same form, without a reload.
  handlers["agion://passage"]({
    payload: { open: { session_id: "b", until: Date.now() + 15 * 60_000 }, key: SAFE_KEY },
  });
  await screen.findByText(/Conversation B/);
});

test("a server that changed can be forgotten, then is tested again", async () => {
  mocked.syncTest.mockResolvedValueOnce({
    ok: false,
    error: "le serveur n'est plus celui que cet ordinateur connaît. S'il a été réinstallé, vérifie",
    fingerprint: null,
    free: 0,
    total: 0,
  });
  open();
  click("Tester la connexion");
  await screen.findByRole("button", { name: "Oublier l'ancienne empreinte" });
  click("Oublier l'ancienne empreinte");
  await screen.findByText(/Connexion réussie/);
  expect(api.syncForget).toHaveBeenCalledOnce();
});

test("unsaved settings neither sync nor open the passage", async () => {
  open();
  const field = await screen.findByLabelText(/Phrase de passe/);
  fireEvent.change(field, { target: { value: "ma phrase" } });
  fireEvent.change(screen.getByLabelText(/Chemin de la clé/), { target: { value: "/autre" } });
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "Ouvrir le pont" }).disabled).toBe(
    true,
  );
  fireEvent.change(screen.getByLabelText(/Nom de cet ordinateur/), { target: { value: "B" } });
  expect(
    screen.getByRole<HTMLButtonElement>("button", { name: "Synchroniser maintenant" }).disabled,
  ).toBe(true);
});

test("the passage stays folded, and asks nothing more, until it is set up", async () => {
  mocked.getPassage.mockResolvedValue({
    open: null,
    key: { ...SAFE_KEY, found: false },
  });
  open(true, "a", { host: "", key: "" });
  await screen.findByText(/Remplis ces deux champs/);
  const folded = screen.getByText("Configurer le pont").closest("details");
  expect(folded?.open).toBe(false);
  expect(screen.queryByLabelText(/Phrase de passe/)).toBeNull();
  expect(screen.queryByText("Ouvrir le pont")).toBeNull();
});
