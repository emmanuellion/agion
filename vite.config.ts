import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { translated } from "./scripts/i18n.mjs";

// Tauri expects a fixed port and does not want Vite to clear the terminal.
export default defineConfig({
  // The texts first: React turns the JSX they sit in into calls.
  plugins: [translated(), react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: "127.0.0.1",
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: process.env.TAURI_ENV_PLATFORM === "windows" ? "chrome105" : "safari15",
    minify: "esbuild",
    // The CSP refuses fonts written as data: URIs, which Vite does to the small ones.
    assetsInlineLimit: (file) => (/\.(woff2?|ttf)$/.test(file) ? false : undefined),
    sourcemap: false,
  },
});
