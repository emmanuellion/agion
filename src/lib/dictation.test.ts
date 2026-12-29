// @vitest-environment jsdom
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { api } from "./api";
import { Dictation, encodePcm, type DictationPhase } from "./dictation";
import type { VoiceStatus } from "./types";

vi.mock("./api", () => ({
  api: {
    voiceTranscribe: vi.fn(),
    voiceCancel: vi.fn(async () => {}),
    voiceStatus: vi.fn(async () => ({ state: "ready", size: null })),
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
    value: { getUserMedia: vi.fn(async () => ({ getTracks: () => [track] })) },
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

test("a refused microphone is said in plain words", async () => {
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
  expect(handlers.onError).toHaveBeenCalledWith(expect.stringContaining("microphone"));
  expect(dictation.current).toBe("idle");
});

test.each([
  ["missing", /Télécharge d'abord le model/],
  ["downloading", /se télécharge encore/],
])("a model that is %s is said before the microphone opens", async (state, message) => {
  status.mockResolvedValueOnce({ state, size: 574_041_195 } as VoiceStatus);
  const { dictation, handlers, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "idle"]);
  expect(handlers.onError).toHaveBeenCalledWith(expect.stringMatching(message));
  expect(navigator.mediaDevices.getUserMedia).not.toHaveBeenCalled();
});

test("an engine whose state is unknown does not stop the dictation", async () => {
  status.mockRejectedValueOnce("panne");
  const { dictation, phases } = setup();
  await dictation.start();
  expect(phases).toEqual(["starting", "recording"]);
  dictation.cancel();
});
