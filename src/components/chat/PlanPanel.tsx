import { useMemo, useState } from "react";
import { Check, ChevronDown, Circle } from "lucide-react";
import type { Message, PlanItem } from "../../lib/types";
import { cn } from "../../lib/format";

/** The plan is whatever the last successful update_plan call returned. */
function latestPlan(messages: Message[]): PlanItem[] {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const message = messages[index];
    if (message.meta?.tool !== "update_plan" || message.meta.is_error) continue;
    try {
      const items = JSON.parse(message.content ?? "")?.result?.items;
      return Array.isArray(items) ? items : [];
    } catch {
      return [];
    }
  }
  return [];
}

export function PlanPanel({
  messages,
  running,
}: {
  messages: Message[];
  running: boolean;
}) {
  const [open, setOpen] = useState(true);
  const items = useMemo(() => latestPlan(messages), [messages]);
  const done = items.filter((item) => item.status === "done").length;

  // A finished plan has nothing left to say once the run is over.
  if (items.length === 0 || (done === items.length && !running)) return null;
  const current = items.find((item) => item.status === "in_progress");

  return (
    <section className="plan" aria-label="Plan de la tâche">
      <div className="plan__box">
        <button
          type="button"
          className="plan__head"
          onClick={() => setOpen((value) => !value)}
          aria-expanded={open}
        >
          <span className="plan__title">Plan</span>
          <span className="plan__count">
            {done} sur {items.length}
          </span>
          {!open && current && (
            <span className="plan__current">{current.text}</span>
          )}
          <span className="plan__bar" aria-hidden>
            <span style={{ transform: `scaleX(${done / items.length})` }} />
          </span>
          <ChevronDown
            size={14}
            className={cn("plan__chevron", open && "is-open")}
            aria-hidden
          />
        </button>
        {open && (
          <ol className="plan__items">
            {items.map((item, index) => (
              <li key={index} className={`is-${item.status}`}>
                {item.status === "done" ? (
                  <Check size={13} aria-hidden />
                ) : item.status === "in_progress" ? (
                  <span className="spinner" aria-hidden />
                ) : (
                  <Circle size={13} aria-hidden />
                )}
                <span>{item.text}</span>
              </li>
            ))}
          </ol>
        )}
      </div>
    </section>
  );
}
