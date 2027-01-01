import { invoke } from "@tauri-apps/api/core";
import ReactDOM from "react-dom/client";
import { chosenLanguage, loadLanguage } from "./lib/i18n";
import { watchErrors } from "./lib/journal";
import type { Config } from "./lib/types";
import "@fontsource-variable/geist";
import "@fontsource-variable/geist/wght-italic.css";
import "@fontsource-variable/geist-mono";
import "./styles/index.css";

// First of all: an error at launch is the one to know about.
watchErrors();

// No window around: a browser, for an Agion on a server.
const remote = !("__TAURI_INTERNALS__" in window);
if (remote) {
  await loadLanguage(chosenLanguage("system"));
  await (await import("./components/remote/enter")).enter();
}

const config = await invoke<Config>("get_config").catch(() => null);
const language = chosenLanguage(config?.ui.language ?? "system");
await loadLanguage(language);
document.documentElement.lang = language;

// After the language: many texts of the components are read once, at import.
const { default: App } = await import("./App");
ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(<App />);
if (remote) await (await import("./components/remote/enter")).stayBeside();
