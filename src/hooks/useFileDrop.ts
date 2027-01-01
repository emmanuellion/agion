import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/** How long files stay over a conversation of the list before it opens. */
const HOLD = 400;

/** Files are dragged over the window. */
let dragged = false;

/** Whether files are dragged over the window: Escape then gives up the drag, and nothing else. */
export const isDraggingFiles = () => dragged;

interface Place {
  session: string | null;
  /** In the list, not on screen. */
  listed: boolean;
}

/** The conversation at a point of the window, given in physical pixels. */
function placeAt({ x, y }: { x: number; y: number }): Place {
  const scale = window.devicePixelRatio;
  const { session, row } =
    document
      .elementFromPoint(x / scale, y / scale)
      ?.closest<HTMLElement>("[data-session], [data-row]")?.dataset ?? {};
  return { session: session ?? row ?? null, listed: row !== undefined };
}

/**
 * Files dropped anywhere on the window. The webview gives their paths, which a
 * browser drop never does. Held over a conversation of the list, they open it
 * with `onHold`, to be dropped in it. Returns the conversation they are dragged over, null
 * elsewhere on the window, and false while nothing is dragged.
 */
export function useFileDrop(
  onDrop: (paths: string[], session: string | null) => void,
  onHold: (session: string) => void,
): string | null | false {
  const [over, setOver] = useState<string | null | false>(false);
  const latest = useRef({ onDrop, onHold });
  latest.current = { onDrop, onHold };

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    let held: string | null = null;
    let timer = 0;
    /** Counts from the moment the files reach a conversation of the list. */
    const hold = (session: string | null) => {
      if (session === held) return;
      window.clearTimeout(timer);
      held = session;
      if (session) timer = window.setTimeout(() => latest.current.onHold(session), HOLD);
    };
    const follow = (position: { x: number; y: number }) => {
      const { session, listed } = placeAt(position);
      hold(listed ? session : null);
      return session;
    };
    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter") {
            // Nothing to drop here, as with a text dragged from another app.
            dragged = payload.paths.length > 0;
            setOver(dragged && follow(payload.position));
          } else if (payload.type === "over") {
            if (dragged) setOver(follow(payload.position));
          } else {
            dragged = false;
            hold(null);
            setOver(false);
            if (payload.type === "drop" && payload.paths.length > 0) {
              latest.current.onDrop(payload.paths, placeAt(payload.position).session);
            }
          }
        })
        .then((stop) => (cancelled ? stop() : (unlisten = stop)))
        .catch(() => undefined);
    } catch {
      // Outside Tauri (tests, a plain browser) there is no webview to listen to.
    }
    return () => {
      cancelled = true;
      dragged = false;
      window.clearTimeout(timer);
      unlisten?.();
    };
  }, []);

  return over;
}
