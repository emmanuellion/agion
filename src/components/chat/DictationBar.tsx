import { useEffect, useRef } from "react";
import { Mic, Square, X } from "lucide-react";
import type { DictationPhase } from "../../lib/dictation";
import { cn } from "../../lib/format";

interface Props {
  phase: DictationPhase;
  partial: string;
  analyser: AnalyserNode | null;
  seconds: number;
  onStop: () => void;
  onCancel: () => void;
}

/** "0:07" */
function clock(seconds: number): string {
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/**
 * The bar shown over the composer while the user dictates: a live waveform of
 * the microphone, the text heard so far, and the way out.
 */
export function DictationBar({ phase, partial, analyser, seconds, onStop, onCancel }: Props) {
  const recording = phase === "recording";
  return (
    <div className={cn("dictation", !recording && "is-busy")} role="status" aria-live="polite">
      <span className="dictation__dot" aria-hidden />
      <Waveform analyser={analyser} />
      <div className="dictation__text">
        {phase === "transcribing" ? (
          <span className="dictation__waiting">Transcription…</span>
        ) : partial ? (
          <span className="dictation__heard">{partial}</span>
        ) : (
          <span className="dictation__hint">Parle, je t'écoute…</span>
        )}
      </div>
      <span className="dictation__time" aria-label={`${seconds} secondes`}>
        {clock(seconds)}
      </span>
      <button
        type="button"
        className="dictation__button"
        onClick={onCancel}
        title="Annuler la dictée (Échap)"
        aria-label="Annuler la dictée"
      >
        <X size={14} aria-hidden />
      </button>
      <button
        type="button"
        className="dictation__button dictation__stop"
        onClick={onStop}
        disabled={!recording}
        title="Arrêter et transcrire (Entrée)"
      >
        <Square size={10} fill="currentColor" aria-hidden />
        Arrêter
        <kbd>Entrée</kbd>
      </button>
    </div>
  );
}

const BARS = 46;
/** Under this level the microphone only hears the room. */
const VOICE = 0.1;

/**
 * Scrolling bars of the microphone's level, drawn on a canvas: the newest on
 * the right. Bars turn to the accent colour and glow when a voice is heard.
 */
function Waveform({ analyser }: { analyser: AnalyserNode | null }) {
  const ref = useRef<HTMLCanvasElement | null>(null);

  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const dpr = window.devicePixelRatio || 1;
    const width = canvas.clientWidth || 220;
    const height = canvas.clientHeight || 34;
    canvas.width = Math.round(width * dpr);
    canvas.height = Math.round(height * dpr);
    ctx.scale(dpr, dpr);
    const style = getComputedStyle(canvas);
    const accent = style.getPropertyValue("--accent").trim() || "#c6613f";
    const quiet = style.getPropertyValue("--line-strong").trim() || "#cfccc1";
    const levels = new Float32Array(BARS);
    const data = new Float32Array(analyser?.fftSize ?? 1024);
    let frame = 0;
    let raf = 0;
    let alive = true;

    const draw = () => {
      if (!alive) return;
      raf = requestAnimationFrame(draw);
      frame += 1;
      // Four frames per bar: about three seconds on screen, slow enough to read.
      if (frame % 4 === 0) {
        levels.copyWithin(0, 1);
        let level = 0;
        if (analyser) {
          analyser.getFloatTimeDomainData(data);
          let sum = 0;
          for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
          const rms = Math.sqrt(sum / data.length);
          level = Math.min(1, Math.pow(rms * 7, 0.65));
        }
        levels[BARS - 1] = level;
      }
      ctx.clearRect(0, 0, width, height);
      const gap = 2;
      const bar = (width - gap * (BARS - 1)) / BARS;
      for (let i = 0; i < BARS; i++) {
        const level = levels[i];
        const heard = level > VOICE;
        const h = Math.max(2, level * (height - 4));
        const x = i * (bar + gap);
        const y = (height - h) / 2;
        ctx.fillStyle = heard ? accent : quiet;
        ctx.globalAlpha = heard ? 1 : 0.55 + level * 2;
        ctx.shadowColor = heard ? accent : "transparent";
        ctx.shadowBlur = heard ? 3 + level * 4 : 0;
        ctx.beginPath();
        ctx.roundRect(x, y, bar, h, bar / 2);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
      ctx.shadowBlur = 0;
    };
    raf = requestAnimationFrame(draw);
    return () => {
      alive = false;
      cancelAnimationFrame(raf);
    };
  }, [analyser]);

  return <canvas ref={ref} className="dictation__wave" aria-hidden />;
}

/** The microphone button of the composer. */
export function MicButton({
  phase,
  onStart,
  onStop,
}: {
  phase: DictationPhase;
  onStart: () => void;
  onStop: () => void;
}) {
  const recording = phase === "recording";
  const busy = phase === "starting" || phase === "transcribing";
  return (
    <button
      type="button"
      className={cn("menu__trigger composer__mic", recording && "is-live")}
      onClick={() => (recording ? onStop() : onStart())}
      disabled={busy}
      aria-pressed={recording}
      aria-label={recording ? "Arrêter la dictée" : "Dicter"}
      title={
        recording
          ? "Arrêter et transcrire (Entrée)"
          : phase === "transcribing"
            ? "Transcription en cours…"
            : "Dicter : ta voix devient du texte"
      }
    >
      <Mic size={14} aria-hidden />
    </button>
  );
}
