import { invoke } from "@tauri-apps/api/core";
import ReactDOM from "react-dom/client";
import { chosenLanguage, loadLanguage } from "./lib/i18n";
import type { Config } from "./lib/types";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist/wght-italic.css";
import "@fontsource-variable/geist-mono";
import "./styles/index.css";

const config = await invoke<Config>("get_config").catch(() => null);
const language = chosenLanguage(config?.ui.language ?? "system");
await loadLanguage(language);
document.documentElement.lang = language;

// After the language: many texts of the components are read once, at import.
const { default: App } = await import("./App");
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<App />);
