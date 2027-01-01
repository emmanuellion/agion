import { invoke } from "@tauri-apps/api/core";

/** An error that comes back at every render must not fill the journal. */
const MOST = 20;

function describe(cause: unknown): string {
  if (!(cause instanceof Error)) return typeof cause === "string" ? cause : JSON.stringify(cause);
  const text = `${cause.name}: ${cause.message}`;
  // WebKit leaves the message out of the stack, Chromium starts it with the message.
  return cause.stack?.startsWith(text) ? cause.stack : `${text}\n${cause.stack ?? ""}`.trim();
}

/** Sends to the journal of Agion the errors of the window that nothing caught. */
export function watchErrors(target: Window = window) {
  const told = new Set<string>();
  const tell = (text: string) => {
    // A notice of the browser about a late layout, not a failure.
    if (!text || text.includes("ResizeObserver")) return;
    if (told.has(text) || told.size >= MOST) return;
    told.add(text);
    // A journal that cannot be written must not make one more error.
    void invoke("log_error", { text }).catch(() => undefined);
  };
  target.addEventListener("error", (event) =>
    tell(event.error ? describe(event.error) : event.message),
  );
  target.addEventListener("unhandledrejection", (event) => tell(describe(event.reason)));
}
