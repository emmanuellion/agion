import { useEffect, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  isPermissionGranted,
  onAction,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import type { SessionSummary } from "../lib/types";
import { api } from "../lib/api";
import type { RunMark } from "./useAgentRun";

/**
 * Sends a system notification when a run waits for a decision or ends while
 * the window is in the background: an unanswered approval stops its run after
 * 5 minutes. A click on it shows its conversation.
 * `shownFailed` tells how the run on screen ended, since its mark is dropped.
 */
export function useRunNotifications(
  runs: Record<string, RunMark>,
  sessions: SessionSummary[],
  shownFailed: boolean,
  onOpen: (id: string) => void,
) {
  const previous = useRef(runs);
  const allowed = useRef<Promise<boolean> | null>(null);
  const openRef = useRef(onOpen);
  openRef.current = onOpen;

  useEffect(() => {
    const before = previous.current;
    previous.current = runs;
    const focused = document.hasFocus();

    const ended = (failed: boolean) => (failed ? "Terminée sur une erreur." : "Réponse prête.");
    const notes: [string, string][] = [];
    for (const [id, old] of Object.entries(before)) {
      if (old.state === "running" && !runs[id]) notes.push([id, ended(shownFailed)]);
    }
    for (const [id, mark] of Object.entries(runs)) {
      const old = before[id];
      if (mark.approval && mark.approval.call_id !== old?.approval?.call_id) {
        notes.push([id, `Attend ta validation : ${mark.approval.summary}`]);
      } else if (mark.state !== "running" && old?.state === "running") {
        notes.push([id, ended(mark.state === "failed")]);
      }
    }
    if (notes.length === 0) return;

    const ask = () =>
      (allowed.current ??= isPermissionGranted().then(
        (granted) => granted || requestPermission().then((answer) => answer === "granted"),
      ));
    // A window put away may still say it has the focus: only a visible one is looked at.
    void Promise.resolve(focused)
      .then((focus) => focus && getCurrentWindow().isVisible())
      .then((seen) => !seen && ask())
      .then((ok) => {
        if (!ok) return;
        for (const [id, body] of notes) {
          const title = sessions.find((item) => item.id === id)?.title ?? "Agion";
          sendNotification({ title, body, extra: { session: id } });
        }
      })
      .catch(() => undefined);
  }, [runs, sessions, shownFailed]);

  useEffect(() => {
    const listener = onAction((event) => {
      const id = event.notification?.extra?.session;
      if (event.actionId !== "tap" || typeof id !== "string") return;
      openRef.current(id);
      // The backend shows the window: minimised, or put away while a task waits.
      void api.showWindow().catch(() => undefined);
    });
    return () => {
      void listener.then((handle) => handle.unregister()).catch(() => undefined);
    };
  }, []);
}
