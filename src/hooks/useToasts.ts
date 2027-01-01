import { useCallback, useEffect, useRef, useState } from "react";
import type { Toast, ToastAction, ToastKind } from "../lib/types";

const LIFETIME_MS = 5000;
/** An offer to undo has to be read, then reached. */
const ACTION_LIFETIME_MS = 8000;

/** An error stays until it is closed: it often says what to do. */
const lifetime = (toast: Toast) =>
  toast.action ? ACTION_LIFETIME_MS : toast.kind === "error" ? null : LIFETIME_MS;

export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);
  // What is on screen, read outside of a render: an action must run only once.
  const shown = useRef<Toast[]>([]);
  const timers = useRef(new Map<string, number>());
  const held = useRef(false);

  const show = useCallback((next: Toast[]) => {
    const gone = shown.current.filter((toast) => !next.includes(toast));
    shown.current = next;
    setToasts(next);
    for (const toast of gone) {
      window.clearTimeout(timers.current.get(toast.id));
      timers.current.delete(toast.id);
    }
    return gone;
  }, []);

  /** Takes it off the screen: what it offered to undo is then final. */
  const dismiss = useCallback(
    (id: string) => {
      const gone = show(shown.current.filter((toast) => toast.id !== id));
      gone.forEach((toast) => toast.action?.onLapse?.());
    },
    [show],
  );

  const act = useCallback(
    (id: string) => {
      const gone = show(shown.current.filter((toast) => toast.id !== id));
      gone.forEach((toast) => toast.action?.run());
    },
    [show],
  );

  const arm = useCallback(
    (toast: Toast) => {
      const delay = lifetime(toast);
      if (delay === null || held.current) return;
      timers.current.set(
        toast.id,
        window.setTimeout(() => dismiss(toast.id), delay),
      );
    },
    [dismiss],
  );

  /** Nothing leaves while the pointer or the focus is on it. */
  const hold = useCallback(
    (on: boolean) => {
      if (held.current === on) return;
      held.current = on;
      timers.current.forEach((timer) => window.clearTimeout(timer));
      timers.current.clear();
      if (!on) shown.current.forEach(arm);
    },
    [arm],
  );

  const push = useCallback(
    (kind: ToastKind, message: string, action?: ToastAction) => {
      // The pointer left with the last one, without an event to say so.
      if (shown.current.length === 0) held.current = false;
      const toast: Toast = { id: crypto.randomUUID(), kind, message, action };
      // The same message twice says nothing more: the new one takes its place.
      const others = shown.current.filter(
        (item) => item.action || item.kind !== kind || item.message !== message,
      );
      const gone = show([...others.slice(-3), toast]);
      gone.forEach((item) => item.action?.onLapse?.());
      arm(toast);
    },
    [arm, show],
  );

  useEffect(() => {
    const pending = timers.current;
    return () => pending.forEach((timer) => window.clearTimeout(timer));
  }, []);

  return { toasts, push, dismiss, act, hold };
}

export type PushToast = ReturnType<typeof useToasts>["push"];
