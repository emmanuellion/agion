import { useEffect, useState } from "react";
import { api, errorMessage } from "../../lib/api";
import type { VoiceStatus } from "../../lib/types";
import { Field, Section, Toggle, type TabProps } from "./fields";

const LANGUAGES: Array<{ id: string; label: string }> = [
  { id: "fr", label: "Français" },
  { id: "en", label: "English" },
  { id: "auto", label: "Détection automatique" },
];

/** What the engine is doing, in one line. */
function describe(
  status: VoiceStatus | null,
  error: string | null,
  wanted: boolean,
): { text: string; tone: "ok" | "wait" | "bad" } {
  if (error) return { text: error, tone: "bad" };
  if (!status) return { text: "Vérification du moteur…", tone: "wait" };
  switch (status.state) {
    case "ready":
      return {
        text: `${status.model} · ${status.device === "cuda" ? "GPU (CUDA)" : "processeur"} · prêt`,
        tone: "ok",
      };
    case "loading":
      return { text: `Chargement de ${status.model}…`, tone: "wait" };
    case "missing":
      return {
        text: "Moteur introuvable : installe Whisper large-v3 (par exemple avec Swarm), puis relance Agion.",
        tone: "bad",
      };
    case "error":
      return { text: status.error ?? "Le moteur n'a pas pu démarrer.", tone: "bad" };
    default:
      return wanted
        ? { text: "Désactivé. Enregistre pour démarrer le moteur.", tone: "wait" }
        : { text: "Désactivé.", tone: "wait" };
  }
}

/** Dictation: the microphone's voice becomes text, with Whisper kept loaded. */
export function VoiceTab({ draft, update }: TabProps) {
  const [status, setStatus] = useState<VoiceStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const on = draft.ui.voice;

  useEffect(() => {
    let alive = true;
    let timer = 0;
    const ask = () => {
      api
        .voiceStatus()
        .then((fresh) => {
          if (!alive) return;
          setStatus(fresh);
          // The model loads for a few seconds at startup: keep looking until it is ready.
          if (fresh.state === "loading" || fresh.state === "off")
            timer = window.setTimeout(ask, 1500);
        })
        .catch((cause) => alive && setError(errorMessage(cause)));
    };
    ask();
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [on]);

  const state = describe(status, error, on);
  return (
    <>
      <Section
        title="Dictée vocale"
        description="Parle au lieu d'écrire : le bouton micro de la zone de saisie transforme ta voix en texte."
      >
        <Toggle
          checked={on}
          onChange={(voice) => update((config) => ({ ...config, ui: { ...config.ui, voice } }))}
          label="Dicter à la voix"
          description="Le moteur reste chargé pendant qu'Agion tourne, pour répondre dès que tu arrêtes de parler. Il occupe la carte graphique même quand tu ne dictes pas."
        />
        <Field
          label="Langue"
          hint="Celle que tu parles. La détection automatique hésite sur les phrases courtes."
        >
          <select
            value={draft.ui.voice_language}
            disabled={!on}
            onChange={(event) =>
              update((config) => ({
                ...config,
                ui: { ...config.ui, voice_language: event.target.value },
              }))
            }
          >
            {LANGUAGES.map((language) => (
              <option key={language.id} value={language.id}>
                {language.label}
              </option>
            ))}
          </select>
        </Field>
      </Section>
      <Section
        title="Moteur"
        description="Whisper large-v3, le même que Swarm, sur la carte graphique."
      >
        <p className={`voice-state is-${state.tone}`} role="status">
          {state.text}
        </p>
        {status?.state === "ready" && status.source && (
          <p className="hint">
            Installation trouvée : {status.source === "Swarm" ? "celle de Swarm" : "celle d'Agion"}.
          </p>
        )}
      </Section>
    </>
  );
}
