import { api, errorMessage } from "./api";
import { MAC } from "./format";

export type DictationPhase = "idle" | "starting" | "recording" | "transcribing";

/** 16 kHz mono samples as base64 of little-endian floats: what the engine reads. */
export function encodePcm(samples: Float32Array): string {
  const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
  let binary = "";
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) {
    binary += String.fromCharCode(...bytes.subarray(i, i + step));
  }
  return btoa(binary);
}

export interface DictationHandlers {
  onPhase: (phase: DictationPhase) => void;
  /** Text of the audio heard so far, while the user still speaks. */
  onPartial: (text: string) => void;
  /** The whole dictation, once the user stopped. */
  onFinal: (text: string) => void;
  onError: (message: string) => void;
  /** The node the waveform reads its levels from; null once recording ends. */
  onAnalyser: (analyser: AnalyserNode | null) => void;
}

const RATE = 16_000;
/** 256 ms of audio per chunk. */
const CHUNK = 4096;
/** How often the live text is refreshed while the user speaks. */
const LIVE_EVERY = 900;

/**
 * Records the microphone at 16 kHz and hands the audio to the Whisper engine,
 * chunk by chunk, for the live text, then all at once when the user stops.
 */
export class Dictation {
  private handlers: DictationHandlers;
  private language: () => string;
  private ctx: AudioContext | null = null;
  private stream: MediaStream | null = null;
  private source: MediaStreamAudioSourceNode | null = null;
  private node: AudioNode | null = null;
  private analyser: AnalyserNode | null = null;
  private session = 0;
  private pending: Float32Array[] = [];
  private timer: number | null = null;
  private sending = false;
  private phase: DictationPhase = "idle";
  /** Bumped by cancel: a start still waiting for the microphone gives up. */
  private run = 0;

  constructor(handlers: DictationHandlers, language: () => string) {
    this.handlers = handlers;
    this.language = language;
  }

  get current(): DictationPhase {
    return this.phase;
  }

  private setPhase(phase: DictationPhase) {
    this.phase = phase;
    this.handlers.onPhase(phase);
  }

  async start(): Promise<void> {
    if (this.phase !== "idle") return;
    const run = ++this.run;
    this.setPhase("starting");
    try {
      // Said before the user speaks for nothing. A status that fails says nothing.
      const engine = await api.voiceStatus().catch(() => null);
      if (this.run !== run) return;
      if (engine?.size && engine.state === "missing") {
        throw new Error("Télécharge d'abord le model de la dictée dans Réglages, « Voix ».");
      }
      if (engine?.state === "downloading") {
        throw new Error("Le model de la dictée se télécharge encore. Réessaie dans un moment.");
      }
      if (!navigator.mediaDevices?.getUserMedia) {
        throw new Error("Ce système ne donne pas accès au microphone.");
      }
      const stream = await navigator.mediaDevices.getUserMedia({
        audio: {
          channelCount: 1,
          echoCancellation: true,
          noiseSuppression: true,
          autoGainControl: true,
        },
      });
      if (this.run !== run) {
        stream.getTracks().forEach((track) => track.stop());
        return;
      }
      const ctx = new AudioContext({ sampleRate: RATE });
      await ctx.resume();
      if (this.run !== run) {
        stream.getTracks().forEach((track) => track.stop());
        void ctx.close();
        return;
      }
      const source = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 1024;
      analyser.smoothingTimeConstant = 0.5;
      source.connect(analyser);
      const node = await this.capture(ctx);
      source.connect(node);
      // The worklet only runs when something pulls it; its output is silent.
      const mute = ctx.createGain();
      mute.gain.value = 0;
      node.connect(mute);
      mute.connect(ctx.destination);
      this.ctx = ctx;
      this.stream = stream;
      this.source = source;
      this.analyser = analyser;
      this.node = node;
      this.session = (Date.now() % 1_000_000_000) * 1000 + Math.floor(Math.random() * 1000);
      this.pending = [];
      this.sending = false;
      this.handlers.onAnalyser(analyser);
      this.setPhase("recording");
      this.timer = window.setInterval(() => void this.send(false), LIVE_EVERY);
    } catch (cause) {
      this.release();
      this.setPhase("idle");
      this.handlers.onError(describe(cause));
    }
  }

  /** Stops the microphone and transcribes everything that was said. */
  async stop(): Promise<void> {
    if (this.phase !== "recording") return;
    this.setPhase("transcribing");
    this.handlers.onAnalyser(null);
    this.release();
    await this.send(true);
    this.setPhase("idle");
  }

  /** Gives the dictation up: nothing is transcribed. */
  cancel(): void {
    if (this.phase === "idle") return;
    this.run += 1;
    const wasRecording = this.phase === "recording" || this.phase === "transcribing";
    this.release();
    if (wasRecording) void api.voiceCancel(this.session).catch(() => {});
    this.setPhase("idle");
  }

  private async capture(ctx: AudioContext): Promise<AudioNode> {
    if (ctx.audioWorklet) {
      try {
        await ctx.audioWorklet.addModule("/pcm-worklet.js");
        const node = new AudioWorkletNode(ctx, "pcm-capture", {
          numberOfInputs: 1,
          numberOfOutputs: 1,
          channelCount: 1,
          processorOptions: { chunk: CHUNK },
        });
        node.port.onmessage = (event) => this.pending.push(event.data as Float32Array);
        return node;
      } catch {
        // An engine without worklets falls back to the script processor below.
      }
    }
    const node = ctx.createScriptProcessor(CHUNK, 1, 1);
    node.onaudioprocess = (event) =>
      this.pending.push(new Float32Array(event.inputBuffer.getChannelData(0)));
    return node;
  }

  private async send(last: boolean): Promise<void> {
    if (last && this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
    if (!last && this.sending) return;
    // The final transcription waits for the live one in flight: the engine takes one at a time.
    while (this.sending) await new Promise((resolve) => setTimeout(resolve, 25));
    const chunks = this.pending;
    this.pending = [];
    const total = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
    if (!last && total === 0) return;
    const audio = new Float32Array(total);
    let at = 0;
    for (const chunk of chunks) {
      audio.set(chunk, at);
      at += chunk.length;
    }
    this.sending = true;
    try {
      const result = await api.voiceTranscribe(
        this.session,
        encodePcm(audio),
        this.language(),
        last,
      );
      if (last) this.handlers.onFinal(result.text);
      else this.handlers.onPartial(result.text);
    } catch (cause) {
      if (last) this.handlers.onError(errorMessage(cause));
    } finally {
      this.sending = false;
    }
  }

  /** Stops the microphone and the audio graph; the chunks already received stay. */
  private release(): void {
    if (this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
    this.handlers.onAnalyser(null);
    try {
      this.node?.disconnect();
      this.source?.disconnect();
      this.analyser?.disconnect();
    } catch {
      /* already gone */
    }
    this.stream?.getTracks().forEach((track) => track.stop());
    if (this.ctx && this.ctx.state !== "closed") void this.ctx.close().catch(() => {});
    this.node = null;
    this.source = null;
    this.analyser = null;
    this.stream = null;
    this.ctx = null;
  }
}

function describe(cause: unknown): string {
  if (cause instanceof DOMException) {
    if (cause.name === "NotAllowedError" || cause.name === "SecurityError") {
      return MAC
        ? "Agion n'a pas accès au microphone. Autorise-le dans Réglages Système, Confidentialité et sécurité, Microphone, puis réessaie."
        : "Agion n'a pas accès au microphone. Autorise-le dans les réglages de Windows, puis réessaie.";
    }
    if (cause.name === "NotFoundError" || cause.name === "OverconstrainedError") {
      return "Aucun microphone trouvé sur cet ordinateur.";
    }
    if (cause.name === "NotReadableError") {
      return "Le microphone est déjà utilisé par un autre programme.";
    }
  }
  return errorMessage(cause);
}
