import { openUrl } from "@tauri-apps/plugin-opener";
import { MAC } from "./format";

/** What the user has to set up before Agion can listen, or read aloud. */
export type VoiceNeed = "model" | "microphone" | "voice";

/** What the window says, and the setting of the page « Voix » it leads to. */
export const VOICE_NEEDS: Record<VoiceNeed, { title: string; body: string; setting: string }> = {
  model: {
    title: "Il manque le model de la dictée",
    body: "Pour transformer ta voix en texte, Agion a besoin d'un model installé sur cet ordinateur. Les réglages disent comment l'obtenir.",
    setting: "Moteur",
  },
  microphone: {
    title: "Agion n'a pas accès au microphone",
    body: "Le système de l'ordinateur bloque le microphone. Les réglages montrent où l'autoriser.",
    setting: "Microphone",
  },
  voice: {
    title: "Il manque une voix pour lire cette réponse",
    body: "Cet ordinateur n'a pas de voix dans la langue de la réponse. Les réglages montrent où en ajouter une.",
    setting: "Lecture à voix haute",
  },
};

const WINDOWS = typeof navigator !== "undefined" && /Windows/.test(navigator.userAgent);
const APPLE = "x-apple.systempreferences:com.apple.";

/** Pages of the system's own settings, null where Agion does not know them. */
export const SYSTEM_PAGES = {
  privacy: MAC ? `${APPLE}settings.PrivacySecurity.extension` : null,
  microphone: MAC
    ? `${APPLE}settings.PrivacySecurity.extension?Privacy_Microphone`
    : WINDOWS
      ? "ms-settings:privacy-microphone"
      : null,
  voices: MAC
    ? `${APPLE}Accessibility-Settings.extension?SpokenContent`
    : WINDOWS
      ? "ms-settings:speech"
      : null,
};

/** The path is written next to the button: a page that does not open is still found. */
export const openSystemPage = (page: string) => void openUrl(page).catch(() => undefined);
