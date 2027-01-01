import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import type { AgentFound, Session, SessionSummary } from "../lib/types";
import { api, errorMessage } from "../lib/api";
import {
  placeBeside,
  splitOf,
  storedSplits,
  storeSplits,
  without,
  type Split,
} from "../lib/splits";
import { useAgentRun } from "./useAgentRun";
import { useEvery } from "./useEvery";
import type { PushToast } from "./useToasts";

/**
 * The conversation list and those on screen. It owns the agent run, because
 * a finished run refreshes the list.
 */
export function useSessions(toast: PushToast, settingsWorkspace: string | undefined) {
  const [sessions, setList] = useState<SessionSummary[]>([]);
  // Deleted for the user, still on the disk while it can be undone. Closing the
  // app in the meantime deletes nothing.
  const binned = useRef(new Set<string>());
  const setSessions = useCallback(
    (list: SessionSummary[]) => setList(list.filter((item) => !binned.current.has(item.id))),
    [],
  );
  const [revision, setRevision] = useState(0);

  const refreshSessions = useCallback(() => {
    setRevision((value) => value + 1);
    void api
      .listSessions()
      .then(setSessions)
      .catch(() => undefined);
  }, [setSessions]);
  // A long run dates its conversation as it goes, and midnight moves the others to "Hier".
  useEvery(() => api.listSessions().then(setSessions, () => undefined), 60_000, []);
  const run = useAgentRun(toast, refreshSessions);
  const { session, show, loaded, focus } = run;
  const currentId = session?.id ?? null;

  const [splits, setSplits] = useState<Split[]>(storedSplits);
  const keepSplits = useCallback((next: Split[]) => {
    setSplits(next);
    storeSplits(next);
  }, []);
  /** Conversations on screen, from left to right. */
  const panes = splitOf(splits, currentId)?.filter(loaded) ?? (currentId ? [currentId] : []);

  // Only the latest click wins: a slow reply for an earlier one is dropped.
  const latestOpen = useRef(0);
  const openSession = useCallback(
    async (id: string, known: Split[]) => {
      const request = ++latestOpen.current;
      const load = async (id: string) => loaded(id) ?? (await api.getSession(id));
      const others = splitOf(known, id)?.filter((item) => item !== id) ?? [];
      const [next, ...beside] = await Promise.all([
        load(id),
        // Gone meanwhile: the rest opens without it.
        ...others.map((other) => load(other).catch(() => null)),
      ]);
      if (request === latestOpen.current) {
        show(
          next!,
          beside.filter((session) => session !== null),
        );
      }
    },
    [show, loaded],
  );

  /** Shows the latest conversation of the list loaded at start, or a new one. */
  const start = useCallback(
    async (list: SessionSummary[]) => {
      if (list.length > 0) {
        setSessions(list);
        const there = without(splits, (id) => !list.some((item) => item.id === id));
        keepSplits(there);
        await openSession(list[0].id, there);
      } else {
        show(await api.createSession());
        setSessions(await api.listSessions());
      }
    },
    // The groups are read once, when the app starts.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [openSession, show, keepSplits, setSessions],
  );

  /** New conversations without a message yet, by kind: the list does not show them. */
  const unsent = useRef<Record<string, string>>({});
  // The copy of a repository belongs to its conversation alone.
  const folder = session?.worktree ? session.worktree.origin : session?.workspace;
  /** With a collection, the conversation starts in that project and takes its folder. */
  const newChat = useCallback(
    async (collection?: string, chat = false) => {
      latestOpen.current += 1;
      try {
        // The one left without a message comes back, with the text typed in it.
        const kind = `${chat} ${collection ?? ""}`;
        const id = unsent.current[kind];
        const left =
          id && !sessions.some((item) => item.id === id)
            ? (loaded(id) ?? (await api.getSession(id).catch(() => null)))
            : null;
        let created = left?.messages.length === 0 ? left : await api.createSession(chat);
        unsent.current[kind] = created.id;
        if (collection) created = await api.setSessionCollection(created.id, collection);
        // Otherwise it stays in the folder of the one on screen.
        else if (!chat && folder) created = await api.setSessionWorkspace(created.id, folder);
        show(created);
        setSessions(await api.listSessions());
        return created.id;
      } catch (cause) {
        toast("error", errorMessage(cause));
        return null;
      }
    },
    [folder, sessions, loaded, show, setSessions, toast],
  );

  const selectSession = useCallback(
    (id: string) => {
      if (id !== currentId) {
        openSession(id, splits).catch((cause) => toast("error", errorMessage(cause)));
      }
    },
    [currentId, openSession, splits, toast],
  );

  /** Opens a copy of a conversation, or of what came before one of its messages. */
  const duplicate = async (id: string, before?: string) => {
    try {
      const copy = await api.duplicateSession(id, before);
      setSessions(await api.listSessions());
      await openSession(copy.id, splits);
      return copy.id;
    } catch (cause) {
      toast("error", errorMessage(cause));
      return null;
    }
  };

  /** Opens a conversation of another agent as one of Agion. */
  const importAgent = async (found: AgentFound) => {
    try {
      const session = await api.importAgentSession(found);
      setSessions(await api.listSessions());
      await openSession(session.id, splits);
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  };

  /** Shows a conversation among those on screen, at place `at` from the left. */
  const openBeside = async (id: string, at: number) => {
    const next = placeBeside(splits, panes, id, at);
    if (next === splits) return;
    try {
      await openSession(id, next);
      keepSplits(next);
    } catch (cause) {
      toast("error", errorMessage(cause));
    }
  };

  /** Takes a conversation out of its group. If it is on screen, the others stay there. */
  const separate = (id: string) => {
    keepSplits(without(splits, (other) => other === id));
    if (!panes.includes(id)) return;
    const others = panes.filter((other) => other !== id);
    const kept = others.find((other) => other === currentId) ?? others[0];
    const [next, ...beside] = [kept, ...others.filter((other) => other !== kept)].flatMap(
      (other) => loaded(other) ?? [],
    );
    if (next) show(next, beside);
  };

  /** Takes conversations that were deleted off the list and the screen. */
  const forget = useCallback(
    async (gone: string[]) => {
      try {
        const list = (await api.listSessions()).filter((item) => !binned.current.has(item.id));
        if (list.length === 0) {
          latestOpen.current += 1;
          show(await api.createSession());
          setSessions(await api.listSessions());
          return;
        }
        setSessions(list);
        const left = without(splits, (other) => gone.includes(other));
        keepSplits(left);
        if (panes.some((id) => gone.includes(id))) {
          await openSession(panes.find((id) => !gone.includes(id)) ?? list[0].id, left);
        }
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [panes, splits, keepSplits, openSession, show, setSessions, toast],
  );

  // Another computer went on with these conversations, or deleted them.
  const received = useRef<(ids: string[]) => void>(() => undefined);
  received.current = (ids) => {
    refreshSessions();
    for (const id of ids) {
      if (!loaded(id) || run.runs[id]?.state === "running") continue;
      api.getSession(id).then(run.rewound, () => void forget([id]));
    }
  };
  useEffect(() => {
    const subscription = listen<string[]>("agion://sessions", (event) =>
      received.current(event.payload),
    );
    return () => void subscription.then((unlisten) => unlisten());
  }, []);

  /** The delay to undo is over: the files go. */
  const empty = useCallback(
    async (ids: string[]) => {
      for (const id of ids) {
        try {
          await api.deleteSession(id);
        } catch (cause) {
          // Still there, so it is shown again.
          toast("error", errorMessage(cause));
        }
        binned.current.delete(id);
      }
      refreshSessions();
    },
    [refreshSessions, toast],
  );

  // Undoing comes later: it must open with what is on screen by then.
  const reopen = useRef(openSession);
  reopen.current = openSession;

  /** Takes conversations off the list. They are deleted once the offer to undo is gone. */
  const deleteSessions = useCallback(
    async (ids: string[]) => {
      if (ids.length === 0) return;
      const seen = panes.find((id) => id === currentId && ids.includes(id));
      const groups = splits;
      ids.forEach((id) => binned.current.add(id));
      await forget(ids);
      const message =
        ids.length > 1 ? `${ids.length} conversations supprimées.` : "Conversation supprimée.";
      toast("info", message, {
        label: "Annuler",
        run: () => {
          ids.forEach((id) => binned.current.delete(id));
          refreshSessions();
          keepSplits(groups);
          if (seen) {
            reopen
              .current(seen, groups)
              .catch((cause: unknown) => toast("error", errorMessage(cause)));
          }
        },
        onLapse: () => void empty(ids),
      });
    },
    [currentId, empty, forget, keepSplits, panes, refreshSessions, splits, toast],
  );

  /** Ends a comparison: one conversation stays, or none. False when it could not, which is said. */
  const endComparison = useCallback(
    async (id: string, all: string[], keep: string | null): Promise<boolean> => {
      let done = true;
      try {
        await api.endComparison(id, keep);
      } catch (cause) {
        toast("error", errorMessage(cause));
        done = false;
      }
      // Even after a failure: some may be gone.
      const left = new Set((await api.listSessions().catch(() => sessions)).map((item) => item.id));
      const gone = all.filter((item) => !left.has(item));
      if (gone.length > 0) await forget(gone);
      // It left its copy for the folder of the project.
      if (done && keep) run.setSession(await api.getSession(keep));
      return done;
    },
    [forget, run, sessions, toast],
  );

  // The settings' folder, then the folders of the latest conversations.
  const workspaces = useMemo(() => {
    // The git copy of a conversation is for it alone.
    const own = sessions.flatMap(({ workspace }) =>
      workspace && !/[\\/]com\.agion\.app[\\/]worktrees[\\/]/.test(workspace) ? [workspace] : [],
    );
    return [...new Set([settingsWorkspace ?? "", ...own])].filter(Boolean).slice(0, 9);
  }, [sessions, settingsWorkspace]);

  const changeWorkspace = useCallback(
    async (id: string, path: string) => {
      try {
        // The settings' folder is stored as no choice, so it follows the settings.
        const own = path === settingsWorkspace ? null : path;
        run.setSession(await api.setSessionWorkspace(id, own));
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [settingsWorkspace, run, setSessions, toast],
  );

  const pickWorkspace = useCallback(
    async (id: string) => {
      try {
        const picked = await api.pickFolder();
        if (picked) await changeWorkspace(id, picked);
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [changeWorkspace, toast],
  );

  /** Shows what these changes made. False when one failed, which is said. */
  const editSessions = useCallback(
    async (...changes: Promise<Session | void>[]): Promise<boolean> => {
      try {
        const done = await Promise.allSettled(changes);
        for (const change of done) {
          if (change.status === "fulfilled" && change.value) run.setSession(change.value);
        }
        setSessions(await api.listSessions());
        const failed = done.find((change) => change.status === "rejected");
        if (failed) throw failed.reason;
        return true;
      } catch (cause) {
        toast("error", errorMessage(cause));
        return false;
      }
    },
    [run, setSessions, toast],
  );

  return {
    run,
    sessions,
    currentId,
    panes,
    splits,
    focus,
    openBeside,
    duplicate,
    importAgent,
    separate,
    revision,
    setRevision,
    start,
    newChat,
    selectSession,
    deleteSessions,
    endComparison,
    workspaces,
    changeWorkspace,
    pickWorkspace,
    editSessions,
  };
}
