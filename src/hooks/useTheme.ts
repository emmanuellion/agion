import { useEffect } from "react";
import { accentFor } from "../lib/look";
import type { Palette, Theme } from "../lib/types";

/** Applies the look of the settings to the document and follows the OS in "system". */
export function useTheme(theme: Theme, palette: Palette, accent: string) {
  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const { dataset, style } = document.documentElement;
    const apply = () => {
      const dark = theme === "dark" || (theme === "system" && media.matches);
      dataset.theme = dark ? "dark" : "light";
      dataset.palette = palette;
      const own = accent ? accentFor(accent, dark) : null;
      // A null value goes back to the one of the palette.
      style.setProperty("--accent", own?.accent ?? null);
      style.setProperty("--accent-text", own?.text ?? null);
      style.setProperty("--accent-soft", own && `color-mix(in srgb, ${own.accent} 16%, var(--bg))`);
    };
    apply();
    try {
      // Read by public/theme.js before React starts, to avoid a flash.
      localStorage.setItem("agion-theme", theme);
      localStorage.setItem("agion-palette", palette);
    } catch {
      /* storage can be unavailable */
    }
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [theme, palette, accent]);
}
