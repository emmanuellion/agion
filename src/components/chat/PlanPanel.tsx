import { useEffect, useMemo, useRef, useState } from "react";
import { Check, ChevronDown, Circle, Pause, X } from "lucide-react";
import type { Message, PlanItem } from "../../lib/types";
import { cn } from "../../lib/format";

/** The plan is whatever the last successful update_plan call returned, with that call's id. */
function latestPlan(messages: Message[]): { id: string | null; items: PlanItem[] } {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message.meta?.tool !== "update_plan" || message.meta.is_error) continue;
    try {
      const items = JSON.parse(message.content ?? "")?.result?.items;
      return { id: message.id, items: Array.isArray(items) ? items : [] };
    } catch {
      return { id: message.id, items: [] };
    }
  }
  return { id: null, items: [] };
}

function isHidden(items: PlanItem[], done: number, closed: boolean) {
  if (items.length === 0) return true;
  // A finished plan has nothing left to say, even while the run goes on; nor one the user closed.
  return done === items.length || closed;
}

/** Status shown for a step: one left in progress by a stopped run is interrupted. */
function stepStatus(item: PlanItem, running: boolean) {
  return item.status === "in_progress" && !running ? "interrupted" : item.status;
}

function StepIcon({ status }: { status: ReturnType<typeof stepStatus> }) {
  if (status === "done") return <Check size={13} aria-hidden />;
  if (status === "in_progress") return <span className="spinner" aria-hidden />;
  if (status === "interrupted") return <Pause size={13} aria-hidden />;
  return <Circle size={13} aria-hidden />;
}

export function PlanPanel({
  messages,
  running,
  waiting = false,
}: {
  messages: Message[];
  running: boolean;
  /** A call waits for approval: the card below needs the room more than the steps. */
  waiting?: boolean;
}) {
  // Unfolded while the agent works through it; afterwards one line is enough, until asked.
  const [unfolded, setOpen] = useState<boolean | null>(null);
  const open = unfolded ?? (running && !waiting);
  // The plan closed by the user, until a new one comes.
  const [dismissed, setDismissed] = useState<string | null>(null);
  const { id, items } = useMemo(() => latestPlan(messages), [messages]);
  const done = items.filter((item) => item.status === "done").length;
  const listRef = useRef<HTMLOListElement | null>(null);
  const currentIndex = items.findIndex((item) => item.status === "in_progress");

  // Follows the step being worked on: the list scrolls to keep it in view.
  useEffect(() => {
    const list = listRef.current;
    if (!list || currentIndex < 0) return;
    const item = list.children[currentIndex] as HTMLElement | undefined;
    if (!item) return;
    const listRect = list.getBoundingClientRect();
    const itemRect = item.getBoundingClientRect();
    const top = itemRect.top - listRect.top + list.scrollTop;
    const bottom = top + itemRect.height;
    if (top < list.scrollTop || bottom > list.scrollTop + list.clientHeight) {
      const smooth = !window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
      list.scrollTo?.({
        top: Math.max(0, top - list.clientHeight / 3),
        behavior: smooth ? "smooth" : "auto",
      });
    }
  }, [currentIndex, items.length, open]);

  if (isHidden(items, done, id === dismissed)) return null;
  const current = items.find((item) => item.status === "in_progress");
  const interrupted = Boolean(current) && !running;

  return (
    <section className={cn("plan", running && "is-running")} aria-label="Plan de la tâche">
      <div className="plan__box">
        <div className="plan__top">
          <button
            type="button"
            className="plan__head"
            onClick={() => setOpen(!open)}
            aria-expanded={open}
          >
            <span className="plan__title">Plan</span>
            <span className="plan__count">
              {done} sur {items.length}
              {interrupted && ", interrompu"}
            </span>
            {!open && current && <span className="plan__current">{current.text}</span>}
            <span className="plan__bar" aria-hidden>
              <span style={{ transform: `scaleX(${done / items.length})` }} />
            </span>
            <ChevronDown size={14} className={cn("plan__chevron", open && "is-open")} aria-hidden />
          </button>
          {!running && (
            <button
              type="button"
              className="icon-button plan__close"
              onClick={() => setDismissed(id)}
              aria-label="Fermer le plan"
              title="Fermer le plan"
            >
              <X size={14} aria-hidden />
            </button>
          )}
        </div>
        {open && (
          <ol className="plan__items" ref={listRef}>
            {items.map((item, index) => (
              <li key={index} className={`is-${stepStatus(item, running)}`}>
                <StepIcon status={stepStatus(item, running)} />
                <span>{item.text}</span>
              </li>
            ))}
          </ol>
        )}
      </div>
    </section>
  );
}
