import { useEffect } from "react";
import type { Theme } from "../lib/types";

const STORAGE_KEY = "agion-theme";

/** Applies the theme setting to the document and follows the OS in "system". */
export function useTheme(theme: Theme) {
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && media.matches);
      document.documentElement.dataset.theme = dark ? "dark" : "light";
    };
    apply();
    try {
      // Read by public/theme.js before React starts, to avoid a flash.
      localStorage.setItem(STORAGE_KEY, theme);
    } catch {
      /* storage can be unavailable */
    }
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme]);
}
