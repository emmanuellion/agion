import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import type { Toast } from "../../lib/types";

export function ToastStack({
  toasts,
  onDismiss,
  onAct,
  onHold,
}: {
  toasts: Toast[];
  onDismiss: (id: string) => void;
  /** The user takes what the toast offers. */
  onAct: (id: string) => void;
  /** The pointer or the focus is on the stack: nothing may leave. */
  onHold: (on: boolean) => void;
}) {
  return (
    <div
      className="toast-stack"
      role="status"
      aria-live="polite"
      onPointerEnter={() => onHold(true)}
      onPointerLeave={() => onHold(false)}
      onFocus={() => onHold(true)}
      onBlur={() => onHold(false)}
    >
      {toasts.map((toast) => {
        const Icon =
          toast.kind === "success"
            ? CheckCircle2
            : toast.kind === "error"
              ? XCircle
              : toast.kind === "warning"
                ? AlertTriangle
                : Info;
        return (
          <div className={`toast toast--${toast.kind}`} key={toast.id}>
            <Icon size={16} className="toast__icon" />
            <span className="toast__message">{toast.message}</span>
            {toast.action && (
              <button type="button" className="toast__action" onClick={() => onAct(toast.id)}>
                {toast.action.label}
              </button>
            )}
            <button
              type="button"
              className="toast__close"
              onClick={() => onDismiss(toast.id)}
              aria-label="Fermer"
            >
              <X size={14} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
