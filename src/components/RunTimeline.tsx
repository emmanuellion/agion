import { X } from "lucide-react";
import type { Message } from "../types";

function timeOf(timestamp: number): string {
  return new Date(timestamp).toLocaleTimeString("fr-FR", {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
  });
}

export function RunTimeline({
  messages,
  onClose,
}: {
  messages: Message[];
  onClose: () => void;
}) {
  const visible = messages.filter((message) => message.role !== "system");
  return (
    <aside className="run-timeline" aria-label="Timeline du run">
      <div className="run-timeline__head">
        <span>Timeline</span>
        <button type="button" className="icon-button small" onClick={onClose} title="Fermer">
          <X size={15} />
        </button>
      </div>
      <div className="run-timeline__body">
        {visible.length === 0 && <div className="run-timeline__empty">Aucun événement.</div>}
        {visible.map((message) => {
          const meta = message.meta ?? {};
          const label =
            message.role === "tool"
              ? meta.summary ?? message.name ?? "Outil"
              : message.role === "user"
                ? "Message utilisateur"
                : "Réponse assistant";
          return (
            <div className={`run-timeline__item is-${message.role}`} key={message.id}>
              <span className="run-timeline__time">{timeOf(message.created_at)}</span>
              <div className="run-timeline__content">
                <strong>{label}</strong>
                {typeof meta.duration_ms === "number" && (
                  <span className="run-timeline__meta">
                    {meta.duration_ms < 1000
                      ? `${meta.duration_ms} ms`
                      : `${(meta.duration_ms / 1000).toFixed(1)} s`}
                  </span>
                )}
                {meta.is_error && <span className="run-timeline__error">échec</span>}
              </div>
            </div>
          );
        })}
      </div>
    </aside>
  );
}
