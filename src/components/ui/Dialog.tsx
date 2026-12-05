import { useEffect, useRef, type ReactNode } from "react";
import { cn } from "../../lib/format";

interface Props {
  label: string;
  onClose: () => void;
  children: ReactNode;
  className?: string;
  /** Where the panel sits: centered, near the top, or docked to the right edge. */
  placement?: "center" | "top" | "side";
  /** Set to false when a stray click must not dismiss a pending decision. */
  closeOnBackdrop?: boolean;
}

/** Modal shell: backdrop, Escape, focus moved in and given back on close. */
export function Dialog({
  label,
  onClose,
  children,
  className,
  placement = "center",
  closeOnBackdrop = true,
}: Props) {
  const panel = useRef<HTMLDivElement>(null);
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    const target = panel.current?.querySelector<HTMLElement>("[autofocus], [data-autofocus]");
    (target ?? panel.current)?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      // Only the topmost dialog answers, so Escape on a confirmation keeps its parent open.
      const dialogs = document.querySelectorAll('[role="dialog"]');
      if (dialogs[dialogs.length - 1] === panel.current) closeRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      previous?.focus();
    };
  }, []);

  return (
    <div
      className={cn("backdrop", `backdrop--${placement}`)}
      onMouseDown={(event) => {
        if (closeOnBackdrop && event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panel}
        className={cn("dialog", className)}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        tabIndex={-1}
      >
        {children}
      </div>
    </div>
  );
}
