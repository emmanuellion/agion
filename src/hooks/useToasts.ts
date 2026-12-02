import { useCallback, useState } from "react";
import type { Toast, ToastKind } from "../lib/types";

const LIFETIME_MS = 5000;

export function useToasts() {
  const [toasts, setToasts] = useState<Toast[]>([]);

  const dismiss = useCallback((id: string) => {
    setToasts((previous) => previous.filter((toast) => toast.id !== id));
  }, []);

  const push = useCallback(
    (kind: ToastKind, message: string) => {
      const id = crypto.randomUUID();
      setToasts((previous) => [...previous.slice(-3), { id, kind, message }]);
      window.setTimeout(() => dismiss(id), LIFETIME_MS);
    },
    [dismiss],
  );

  return { toasts, push, dismiss };
}

export type PushToast = ReturnType<typeof useToasts>["push"];
