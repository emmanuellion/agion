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
import { chime } from "../lib/chime";
import { told } from "../lib/i18n";
import type { RunMark } from "./useAgentRun";

/**
 * Sends a system notification when a run waits for a decision or ends while
 * the window is in the background: an unanswered approval stops its run after
 * 5 minutes. A click on it shows its conversation.
 * With `sounds`, each of them is heard too, window in front or not.
 * `shownFailed` tells how a run on screen ended, since its mark is dropped.
 */
export function useRunNotifications(
  runs: Record<string, RunMark>,
  sessions: SessionSummary[],
  shownFailed: (id: string) => boolean,
  onOpen: (id: string) => void,
  sounds = false,
) {
  const previous = useRef(runs);
  const allowed = useRef<Promise<boolean> | null>(null);
  const openRef = useRef(onOpen);
  openRef.current = onOpen;
  const soundsRef = useRef(sounds);
  soundsRef.current = sounds;

  useEffect(() => {
    const before = previous.current;
    previous.current = runs;
    const focused = document.hasFocus();

    const ended = (failed: boolean) => (failed ? "Terminée sur une erreur." : "Réponse prête.");
    const notes: [string, string][] = [];
    for (const [id, old] of Object.entries(before)) {
      if (old.state === "running" && !runs[id]) notes.push([id, ended(shownFailed(id))]);
    }
    for (const [id, mark] of Object.entries(runs)) {
      const old = before[id];
      if (mark.approval && mark.approval.call_id !== old?.approval?.call_id) {
        notes.push([id, `Attend ta validation : ${told(mark.approval.summary)}`]);
      } else if (mark.state !== "running" && old?.state === "running") {
        notes.push([id, ended(mark.state === "failed")]);
      }
    }
    if (notes.length === 0) return;
    if (soundsRef.current) {
      const asks = Object.entries(runs).some(
        ([id, mark]) => mark.approval && mark.approval.call_id !== before[id]?.approval?.call_id,
      );
      chime(asks ? "ask" : "done");
    }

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
