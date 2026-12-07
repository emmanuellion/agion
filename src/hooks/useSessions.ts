import { useCallback, useMemo, useRef, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type { Session, SessionSummary } from "../lib/types";
import { api, errorMessage } from "../lib/api";
import { useAgentRun } from "./useAgentRun";
import type { PushToast } from "./useToasts";

/**
 * The conversation list and the one on screen. It owns the agent run, because
 * a finished run refreshes the list.
 */
export function useSessions(toast: PushToast, settingsWorkspace: string | undefined) {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [revision, setRevision] = useState(0);

  const refreshSessions = useCallback(() => {
    setRevision((value) => value + 1);
    void api
      .listSessions()
      .then(setSessions)
      .catch(() => undefined);
  }, []);
  const run = useAgentRun(toast, refreshSessions);
  const { session, show } = run;
  const currentId = session?.id ?? null;

  // Only the latest click wins: a slow reply for an earlier one is dropped.
  const latestOpen = useRef(0);
  const openSession = useCallback(
    async (id: string) => {
      const request = ++latestOpen.current;
      const next = await api.getSession(id);
      if (request === latestOpen.current) show(next);
    },
    [show],
  );

  /** Shows the latest conversation of the list loaded at start, or a new one. */
  const start = useCallback(
    async (list: SessionSummary[]) => {
      if (list.length > 0) {
        setSessions(list);
        await openSession(list[0].id);
      } else {
        show(await api.createSession());
        setSessions(await api.listSessions());
      }
    },
    [openSession, show],
  );

  /** With a collection, the conversation starts in that project and takes its folder. */
  const newChat = useCallback(
    async (collection?: string) => {
      latestOpen.current += 1;
      try {
        let created = await api.createSession();
        if (collection) created = await api.setSessionCollection(created.id, collection);
        // Otherwise it stays in the folder of the one on screen.
        else if (session?.workspace)
          created = await api.setSessionWorkspace(created.id, session.workspace);
        show(created);
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [session?.workspace, show, toast],
  );

  const selectSession = useCallback(
    (id: string) => {
      if (id !== currentId) {
        openSession(id).catch((cause) => toast("error", errorMessage(cause)));
      }
    },
    [currentId, openSession, toast],
  );

  const deleteSession = useCallback(
    async (id: string) => {
      try {
        await api.deleteSession(id);
        const list = await api.listSessions();
        if (list.length === 0) {
          latestOpen.current += 1;
          show(await api.createSession());
          setSessions(await api.listSessions());
          return;
        }
        setSessions(list);
        if (id === currentId) await openSession(list[0].id);
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, openSession, show, toast],
  );

  const rename = useCallback(
    async (title: string) => {
      if (!currentId) return;
      try {
        run.setSession(await api.renameSession(currentId, title));
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, run, toast],
  );

  // The settings' folder, then the folders of the latest conversations.
  const workspaces = useMemo(() => {
    const own = sessions.flatMap((item) => (item.workspace ? [item.workspace] : []));
    return [...new Set([settingsWorkspace ?? "", ...own])].filter(Boolean).slice(0, 9);
  }, [sessions, settingsWorkspace]);

  const changeWorkspace = useCallback(
    async (path: string) => {
      if (!currentId) return;
      try {
        // The settings' folder is stored as no choice, so it follows the settings.
        const own = path === settingsWorkspace ? null : path;
        run.setSession(await api.setSessionWorkspace(currentId, own));
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, settingsWorkspace, run, toast],
  );

  const pickWorkspace = useCallback(async () => {
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked === "string") await changeWorkspace(picked);
  }, [changeWorkspace]);

  const editSessions = useCallback(
    async (change: Promise<Session | void>) => {
      try {
        const updated = await change;
        if (updated && updated.id === currentId) run.setSession(updated);
        setSessions(await api.listSessions());
      } catch (cause) {
        toast("error", errorMessage(cause));
      }
    },
    [currentId, run, toast],
  );

  return {
    run,
    sessions,
    currentId,
    revision,
    setRevision,
    start,
    newChat,
    selectSession,
    deleteSession,
    rename,
    workspaces,
    changeWorkspace,
    pickWorkspace,
    editSessions,
  };
}
