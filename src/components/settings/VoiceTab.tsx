import { useCallback, useEffect, useState } from "react";
import { REMOTE } from "../../lib/host";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { formatBytes, MAC } from "../../lib/format";
import type { VoiceStatus } from "../../lib/types";
import { localVoices, onVoices, speak, stopSpeaking, useSpeaking } from "../../lib/speech";
import { openSystemPage, SYSTEM_PAGES } from "../../lib/voiceNeeds";
import { Select } from "../ui/Select";
import { Field, Section, Toggle, type TabProps } from "./fields";

const LANGUAGES: Array<{ id: string; label: string }> = [
  { id: "fr", label: "Français" },
  { id: "en", label: "English" },
  { id: "auto", label: "Détection automatique" },
];

const DEVICES: Record<string, string> = {
  cuda: "GPU (CUDA)",
  metal: "puce graphique du Mac",
};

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
        text: `${status.model} · ${DEVICES[status.device ?? ""] ?? "processeur"} · prêt`,
        tone: "ok",
      };
    case "idle":
      return { text: `${status.model} · installé, se charge quand tu dictes`, tone: "ok" };
    case "loading":
      return { text: `Chargement de ${status.model}…`, tone: "wait" };
    case "downloading":
      return {
        text: `Téléchargement : ${formatBytes(status.done)} sur ${formatBytes(status.size ?? 0)}.`,
        tone: "wait",
      };
    case "missing":
      if (status.size !== null)
        return {
          text: `Il faut télécharger un model de ${formatBytes(status.size)}, une seule fois.`,
          tone: "wait",
        };
      return {
        text: "Moteur introuvable : installe Whisper large-v3 (par exemple avec Swarm), puis relance Agion.",
        tone: "bad",
      };
    case "error":
      return {
        text: status.error ? told(status.error) : "Le moteur n'a pas pu démarrer.",
        tone: "bad",
      };
    default:
      return wanted
        ? { text: "Désactivé. Enregistre pour activer la dictée.", tone: "wait" }
        : { text: "Désactivé.", tone: "wait" };
  }
}

const SPEEDS: Array<{ rate: number; label: string }> = [
  { rate: 0.8, label: "Lente" },
  { rate: 1, label: "Normale" },
  { rate: 1.25, label: "Rapide" },
  { rate: 1.5, label: "Très rapide" },
];
const SAMPLE = "settings-sample";
const languages = new Intl.DisplayNames(["fr-FR"], { type: "language" });

/** The voice that reads the answers, one of those of the computer. */
function Reading({ draft, update }: Pick<TabProps, "draft" | "update">) {
  const [voices, setVoices] = useState(localVoices);
  const [problem, setProblem] = useState<string | null>(null);
  const reading = useSpeaking() === SAMPLE;
  const { speech_voice, speech_rate } = draft.ui;
  useEffect(() => onVoices(() => setVoices(localVoices())), []);
  useEffect(() => () => stopSpeaking(SAMPLE), []);
  const change = (ui: Partial<typeof draft.ui>) =>
    update((config) => ({ ...config, ui: { ...config.ui, ...ui } }));

  return (
    <Section
      title="Lecture à voix haute"
      description="Sous chaque réponse, « Lire à voix haute » la fait lire par une voix de cet ordinateur. Le code, les schémas et les adresses des liens ne sont pas lus."
    >
      <Field
        label="Voix"
        hint="Un texte dans une autre langue que celle de la voix choisie est lu par une voix de sa langue."
      >
        <Select
          value={speech_voice}
          onChange={(voice) => change({ speech_voice: voice })}
          options={[
            { id: "", label: "Automatique" },
            ...(speech_voice && !voices.some((voice) => voice.voiceURI === speech_voice)
              ? [{ id: speech_voice, label: "Voix introuvable sur cet ordinateur" }]
              : []),
            ...voices
              .filter((voice) => /^(fr|en)/i.test(voice.lang))
              .sort((a, b) => a.lang.localeCompare(b.lang) || a.name.localeCompare(b.name))
              .map((voice) => ({
                id: voice.voiceURI,
                label: voice.name,
                group: languages.of(voice.lang.replace("_", "-")),
              })),
          ]}
        />
      </Field>
      <Field label="Vitesse de lecture">
        <Select
          value={speech_rate}
          onChange={(rate) => change({ speech_rate: rate })}
          options={[
            ...(SPEEDS.some(({ rate }) => rate === speech_rate)
              ? []
              : [{ id: speech_rate, label: speech_rate.toLocaleString("fr-FR") }]),
            ...SPEEDS.map(({ rate, label }) => ({ id: rate, label })),
          ]}
        />
      </Field>
      <div className="row">
        <button
          type="button"
          className="button"
          onClick={() => {
            if (reading) return stopSpeaking();
            const chosen = voices.find((voice) => voice.voiceURI === speech_voice);
            const text = chosen?.lang.toLowerCase().startsWith("en")
              ? "This is the voice that reads the answers to you."
              : "Voici la voix qui te lit les réponses.";
            setProblem(speak(SAMPLE, text, { voice: speech_voice, rate: speech_rate }));
          }}
        >
          {reading ? "Arrêter l'exemple" : "Écouter un exemple"}
        </button>
        {!REMOTE && SYSTEM_PAGES.voices && (
          <button
            type="button"
            className="button"
            onClick={() => openSystemPage(SYSTEM_PAGES.voices!)}
          >
            Ouvrir les voix du système
          </button>
        )}
      </div>
      {problem && (
        <p className="form-error" role="alert">
          {problem}. Ajoute une voix dans les réglages du système.
        </p>
      )}
      {MAC && (
        <p className="hint">
          Pour ajouter une voix : Réglages Système, Accessibilité, la partie sur la lecture du
          contenu, puis la liste des voix du système.
        </p>
      )}
    </Section>
  );
}

/** On a server, no dictation: its engine needs the graphics chip of a computer. */
export function VoiceTab(props: TabProps) {
  return (
    <>
      {!REMOTE && <Dictation {...props} />}
      <Reading draft={props.draft} update={props.update} />
    </>
  );
}

/** Dictation: the microphone's voice becomes text, with Whisper. */
function Dictation({ draft, update }: TabProps) {
  const [status, setStatus] = useState<VoiceStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const on = draft.ui.voice;

  const waiting =
    !status ||
    status.state === "loading" ||
    status.state === "off" ||
    status.state === "downloading";

  const look = useCallback(
    () => api.voiceStatus().then(setStatus, (cause) => setError(errorMessage(cause))),
    [],
  );
  useEffect(() => {
    void look();
    // The model loads for a few seconds, and downloads for a few minutes.
    if (!waiting) return;
    const timer = window.setInterval(() => void look(), 1000);
    return () => window.clearInterval(timer);
  }, [on, waiting, look]);

  const act = async (action: () => Promise<void>, next: VoiceStatus["state"]) => {
    setError(null);
    try {
      await action();
      // Shown at once: the work starts in the background, a moment later.
      setStatus((now) => now && { ...now, state: next, done: 0, error: null });
    } catch (cause) {
      setError(errorMessage(cause));
    }
  };

  const state = describe(status, error, on);
  // Only macOS has a model that Agion downloads itself.
  const mac = status ? status.size !== null : MAC;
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
          description={`Le moteur se charge quand tu commences à dicter, et occupe alors ${mac ? "environ 750 Mo de mémoire" : "la carte graphique"}. Après 10 minutes sans dictée, il se décharge.`}
        />
        <Field
          label="Langue"
          hint="Celle que tu parles. La détection automatique hésite sur les phrases courtes."
        >
          <Select
            value={draft.ui.voice_language}
            disabled={!on}
            options={LANGUAGES}
            onChange={(voice_language) =>
              update((config) => ({ ...config, ui: { ...config.ui, voice_language } }))
            }
          />
        </Field>
      </Section>
      <Section
        title="Moteur"
        description={
          mac
            ? "Whisper large-v3 turbo, sur la puce graphique du Mac. Ta voix ne quitte pas cet ordinateur."
            : "Whisper large-v3, le même que Swarm, sur la carte graphique."
        }
      >
        <div className="action">
          <p className={`voice-state is-${state.tone}`} role="status">
            {state.text}
          </p>
          {status && mac && status.state === "missing" && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.voiceInstall, "downloading")}
            >
              Télécharger le model
            </button>
          )}
          {status && mac && status.state === "downloading" && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.voiceRemove, "missing")}
            >
              Annuler le téléchargement
            </button>
          )}
          {status && mac && ["idle", "ready", "error"].includes(status.state) && (
            <button
              type="button"
              className="button"
              onClick={() => void act(api.voiceRemove, "missing")}
            >
              Supprimer le model
            </button>
          )}
        </div>
        {status?.state === "downloading" && (
          <progress
            className="meaning-progress"
            max={status.size ?? undefined}
            value={status.done}
            aria-label="Téléchargement du model de la dictée"
          />
        )}
        {status?.state === "missing" && status.error && (
          <p className="form-error" role="alert">
            {told(status.error)}
          </p>
        )}
        {(status?.state === "ready" || status?.state === "idle") && status.source && !mac && (
          <p className="hint">
            Installation trouvée : {status.source === "Swarm" ? "celle de Swarm" : "celle d'Agion"}.
          </p>
        )}
      </Section>
      <Section
        title="Microphone"
        description="Le système de l'ordinateur doit autoriser Agion à l'écouter. Il le demande à la première dictée."
      >
        <div className="action">
          <p className="action__text">
            {MAC
              ? "Si tu as refusé : Réglages Système, Confidentialité et sécurité, Microphone, puis active Agion. S'il est déjà activé, désactive-le et réactive-le : macOS peut l'oublier après une mise à jour. Relance ensuite Agion."
              : "Si la dictée est bloquée, autorise le microphone pour les applications de bureau dans les réglages de confidentialité du système."}
          </p>
          {SYSTEM_PAGES.microphone && (
            <button
              type="button"
              className="button"
              onClick={() => openSystemPage(SYSTEM_PAGES.microphone!)}
            >
              Ouvrir l'autorisation du microphone
            </button>
          )}
        </div>
      </Section>
    </>
  );
}
