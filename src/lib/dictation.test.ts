// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "./api";
import { Dictation, encodePcm, type DictationPhase } from "./dictation";
import type { VoiceStatus } from "./types";

vi.mock("./api", () => ({
  api: {
    voiceTranscribe: vi.fn(),
    voiceCancel: vi.fn(async () => {}),
    logError: vi.fn(async () => {}),
    voiceStatus: vi.fn(async () => ({ state: "ready", size: null })),
    voiceStart: vi.fn(async () => {}),
  },
  errorMessage: (cause: unknown) => String(cause),
}));

const transcribe = vi.mocked(api.voiceTranscribe);
const cancel = vi.mocked(api.voiceCancel);
const status = vi.mocked(api.voiceStatus);

/** A microphone and an audio graph that exist only in the test. */
class FakeNode {
  port = { onmessage: null as ((event: { data: Float32Array }) => void) | null };
  connect() {}
  disconnect() {}
}

let lastWorklet: FakeNode | null = null;
const track = { stop: vi.fn() };

class FakeAudioContext {
  state = "running";
  destination = {};
  audioWorklet = { addModule: vi.fn(async () => {}) };
  resume = vi.fn(async () => {});
  close = vi.fn(async () => {
    this.state = "closed";
  });
  createMediaStreamSource() {
    return { connect() {}, disconnect() {} };
  }
  createAnalyser() {
    return { fftSize: 1024, smoothingTimeConstant: 0.5, connect() {}, disconnect() {} };
  }
  createGain() {
    return { gain: { value: 1 }, connect() {}, disconnect() {} };
  }
}

beforeEach(() => {
  transcribe.mockReset();
  cancel.mockClear();
  track.stop.mockClear();
  lastWorklet = null;
  vi.stubGlobal("AudioContext", FakeAudioContext);
  vi.stubGlobal(
    "AudioWorkletNode",
    class extends FakeNode {
      constructor() {
        super();
        lastWorklet = this;
      }
    },
  );
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      getUserMedia: vi.fn(async () => ({
        getTracks: () => [track],
        getAudioTracks: () => [{ label: "Casque" }],
      })),
    },
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

function setup() {
  const phases: DictationPhase[] = [];
  const handlers = {
    onPhase: (phase: DictationPhase) => phases.push(phase),
    onPartial: vi.fn(),
    onFinal: vi.fn(),
    onError: vi.fn(),
    onNeed: vi.fn(),
    onAnalyser: vi.fn(),
  };
  const dictation = new Dictation(handlers, () => "fr");
  return { dictation, handlers, phases };
}

test("samples go to the engine as base64 of little-endian floats", () => {
  const encoded = encodePcm(new Float32Array([1, -1]));
  const bytes = Uint8Array.from(atob(encoded), (char) => char.charCodeAt(0));
  expect(bytes.length).toBe(8);
  // 1.0f = 0x3f800000, -1.0f = 0xbf800000, written from the lowest byte.
  expect([...bytes]).toEqual([0, 0, 0x80, 0x3f, 0, 0, 0x80, 0xbf]);
});

test("recording sends the audio in chunks, then the whole dictation once", async () => {
  transcribe.mockResolvedValue({ text: "bonjour", language: "fr", elapsed_ms: 12 });
  const { dictation, handlers, phases } = setup();

  await dictation.start();
  expect(phases).toEqual(["starting", "recording"]);
  expect(handlers.onAnalyser).toHaveBeenCalledWith(expect.anything());

  // The worklet hands over what the microphone heard.
  lastWorklet!.port.onmessage?.({ data: new Float32Array([0.25, 0.25]) });
  lastWorklet!.port.onmessage?.({ data: new Float32Array([0.5, 0.5]) });

  await dictation.stop();
  expect(phases).toEqual(["starting", "recording", "transcribing", "idle"]);
  expect(transcribe).toHaveBeenCalledTimes(1);
  const [session, chunk, language, last] = transcribe.mock.calls[0];
  expect(typeof session).toBe("number");
  expect(language).toBe("fr");
  expect(last).toBe(true);
  // Both chunks, in order: 4 samples of 4 bytes.
  const bytes = Uint8Array.from(atob(chunk), (char) => char.charCodeAt(0));
  expect(bytes.length).toBe(16);
  expect(handlers.onFinal).toHaveBeenCalledWith("bonjour");
  // The microphone is given back as soon as the user stops.
  expect(track.stop).toHaveBeenCalled();
});

test("cancelling gives the microphone back and transcribes nothing", async () => {
  const { dictation, handlers, phases } = setup();
  await dictation.start();
  dictation.cancel();
  expect(phases).toEqual(["starting", "recording", "idle"]);
  expect(track.stop).toHaveBeenCalled();
  expect(cancel).toHaveBeenCalledTimes(1);
  expect(transcribe).not.toHaveBeenCalled();
  expect(handlers.onFinal).not.toHaveBeenCalled();
});

test("a refused microphone leads to its setting", async () => {
  Object.defineProperty(navigator, "mediaDevices", {
    configurable: true,
    value: {
      getUserMedia: vi.fn(async () => {
        throw new DOMException("denied", "NotAllowedError");
      }),
    },
  });
  const { dictation, handlers, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "idle"]);
  expect(handlers.onNeed).toHaveBeenCalledWith("microphone");
  expect(handlers.onError).not.toHaveBeenCalled();
  expect(dictation.current).toBe("idle");
});

test.each([574_041_195, null])("a missing model leads to its setting (%s)", async (size) => {
  status.mockResolvedValueOnce({ state: "missing", size } as VoiceStatus);
  const { dictation, handlers, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "idle"]);
  expect(handlers.onNeed).toHaveBeenCalledWith("model");
  expect(navigator.mediaDevices.getUserMedia).not.toHaveBeenCalled();
});

test("a model still downloading is said before the microphone opens", async () => {
  status.mockResolvedValueOnce({ state: "downloading", size: 574_041_195 } as VoiceStatus);
  const { dictation, handlers, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "idle"]);
  expect(handlers.onError).toHaveBeenCalledWith(expect.stringMatching(/se télécharge encore/));
  expect(navigator.mediaDevices.getUserMedia).not.toHaveBeenCalled();
});

test("an engine whose state is unknown does not stop the dictation", async () => {
  status.mockRejectedValueOnce("panne");
  const { dictation, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "recording"]);
  dictation.cancel();
});

const answer = (text: string) => ({ text, language: "fr", elapsed_ms: 1 });

/** Speaks long enough for one live text, then stops. */
async function dictated(dictation: Dictation) {
  vi.useFakeTimers();
  try {
    await dictation.start();
    lastWorklet!.port.onmessage?.({ data: new Float32Array(1600).fill(0.25) });
    await vi.advanceTimersByTimeAsync(1000);
    await dictation.stop();
  } finally {
    vi.useRealTimers();
  }
}

test("the live text is kept when the final one is empty", async () => {
  transcribe.mockResolvedValueOnce(answer("bonjour")).mockResolvedValueOnce(answer(""));
  const { dictation, handlers } = setup();
  await dictated(dictation);
  expect(handlers.onFinal).toHaveBeenCalledWith("bonjour");
  expect(handlers.onError).not.toHaveBeenCalled();
});

test("the live text is kept when the final transcription fails, and the failure is told", async () => {
  transcribe.mockResolvedValueOnce(answer("bonjour")).mockRejectedValueOnce("panne");
  const { dictation, handlers } = setup();
  await dictated(dictation);
  expect(handlers.onFinal).toHaveBeenCalledWith("bonjour");
  expect(handlers.onError).toHaveBeenCalledWith("panne");
});

test("a dictation without any text names the microphone, and the journal has its level", async () => {
  transcribe.mockResolvedValue(answer(""));
  const { dictation, handlers } = setup();
  await dictated(dictation);
  expect(handlers.onError).toHaveBeenCalledWith(expect.stringContaining("Casque"));
  expect(api.logError).toHaveBeenCalledWith(expect.stringMatching(/0\.1 s, niveau 0\.2500/));
});

test("a dictation cancelled while it is transcribed writes nothing", async () => {
  let finish = (_: ReturnType<typeof answer>) => {};
  transcribe.mockReturnValue(new Promise((resolve) => (finish = resolve)));
  const { dictation, handlers } = setup();
  await dictation.start();
  const stopped = dictation.stop();
  dictation.cancel();
  finish(answer("bonjour"));
  await stopped;
  expect(handlers.onFinal).not.toHaveBeenCalled();
  expect(handlers.onError).not.toHaveBeenCalled();
});
