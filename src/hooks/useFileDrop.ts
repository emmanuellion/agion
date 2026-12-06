import { useEffect, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

/**
 * Files dropped anywhere on the window. The webview gives their paths, which a
 * browser drop never does. Returns whether files are being dragged over it.
 */
export function useFileDrop(onDrop: (paths: string[]) => void): boolean {
  const [over, setOver] = useState(false);
  const latest = useRef(onDrop);
  latest.current = onDrop;

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    try {
      getCurrentWebview()
        .onDragDropEvent((event) => {
          const payload = event.payload;
          if (payload.type === "enter") setOver(payload.paths.length > 0);
          else if (payload.type === "leave") setOver(false);
          else if (payload.type === "drop") {
            setOver(false);
            if (payload.paths.length > 0) latest.current(payload.paths);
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
