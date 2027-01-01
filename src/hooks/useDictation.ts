import { useCallback, useEffect, useRef, useState } from "react";
import type { VoiceNeed } from "../lib/voiceNeeds";
import { Dictation, type DictationPhase } from "../lib/dictation";

export interface DictationState {
  phase: DictationPhase;
  /** What the engine heard so far, while the user still speaks. */
  partial: string;
  /** Levels of the microphone, for the waveform. */
  analyser: AnalyserNode | null;
  /** Seconds since recording started. */
  seconds: number;
  start: () => Promise<void>;
  stop: () => Promise<void>;
  cancel: () => void;
}

/**
 * The microphone of the composer. The engine is Whisper, loaded by the first
 * dictation; this only records, shows the levels and hands the text back.
 */
export function useDictation(
  language: string,
  onFinal: (text: string) => void,
  onError: (message: string) => void,
  onNeed: (need: VoiceNeed) => void,
): DictationState {
  const [phase, setPhase] = useState<DictationPhase>("idle");
  const [partial, setPartial] = useState("");
  const [analyser, setAnalyser] = useState<AnalyserNode | null>(null);
  const [seconds, setSeconds] = useState(0);
  const ref = useRef<Dictation | null>(null);
  const final = useRef(onFinal);
  const failed = useRef(onError);
  const needed = useRef(onNeed);
  const lang = useRef(language);
  final.current = onFinal;
  failed.current = onError;
  needed.current = onNeed;
  lang.current = language;

  const ensure = useCallback(() => {
    if (!ref.current) {
      ref.current = new Dictation(
        {
          onPhase: setPhase,
          onPartial: setPartial,
          onFinal: (text) => {
            setPartial("");
            final.current(text);
          },
          onError: (message) => {
            setPartial("");
            failed.current(message);
          },
          onNeed: (need) => needed.current(need),
          onAnalyser: setAnalyser,
        },
        () => lang.current,
      );
    }
    return ref.current;
  }, []);

  const start = useCallback(() => ensure().start(), [ensure]);
  const stop = useCallback(() => ensure().stop(), [ensure]);
  const cancel = useCallback(() => ensure().cancel(), [ensure]);

  useEffect(() => {
    if (phase !== "recording") {
      setSeconds(0);
      return;
    }
    const began = Date.now();
    setSeconds(0);
    const timer = window.setInterval(
      () => setSeconds(Math.floor((Date.now() - began) / 1000)),
      250,
    );
    return () => clearInterval(timer);
  }, [phase]);

  // Leaving the conversation while recording gives the microphone back.
  useEffect(() => () => ref.current?.cancel(), []);

  return { phase, partial, analyser, seconds, start, stop, cancel };
}
