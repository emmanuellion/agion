import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/** The conversation shown at a point of the window, given in physical pixels. */
function sessionAt({ x, y }: { x: number; y: number }): string | null {
  const scale = window.devicePixelRatio;
  const pane = document
    .elementFromPoint(x / scale, y / scale)
    ?.closest<HTMLElement>("[data-session]");
  return pane?.dataset.session ?? null;
}

/**
 * Files dropped anywhere on the window. The webview gives their paths, which a
 * browser drop never does. Returns the conversation they are dragged over, null
 * elsewhere on the window, and false while nothing is dragged.
 */
export function useFileDrop(
  onDrop: (paths: string[], session: string | null) => void,
): string | null | false {
  const [over, setOver] = useState<string | null | false>(false);
  const latest = useRef(onDrop);
  latest.current = onDrop;

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter") {
            setOver(payload.paths.length > 0 && sessionAt(payload.position));
          } else if (payload.type === "over") {
            const session = sessionAt(payload.position);
            setOver((previous) => previous !== false && session);
          } else if (payload.type === "leave") setOver(false);
          else if (payload.type === "drop") {
            setOver(false);
            if (payload.paths.length > 0) {
              latest.current(payload.paths, sessionAt(payload.position));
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
      unlisten?.();
    };
  }, []);

  return over;
}
