import { useCallback, useEffect, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";

const STORAGE = "agion-zoom";
const STEPS = [0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];

const stored = () => {
  const kept = Number(localStorage.getItem(STORAGE));
  return STEPS.includes(kept) ? kept : 1;
};

/** The size of the whole window's content, kept from one start to the next. */
export function useZoom() {
  const [zoom, setZoom] = useState(stored);

  useEffect(() => {
    localStorage.setItem(STORAGE, String(zoom));
    // Outside of Tauri there is no webview to ask.
    void Promise.resolve()
      .then(() => getCurrentWebview().setZoom(zoom))
      .catch(() => undefined);
  }, [zoom]);

  /** One step larger (1) or smaller (-1); 0 goes back to the normal size. */
  return useCallback((by: -1 | 0 | 1) => {
    setZoom((now) => (by === 0 ? 1 : (STEPS[STEPS.indexOf(now) + by] ?? now)));
  }, []);
}
