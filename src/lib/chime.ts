let audio: AudioContext | null = null;

/** Two soft notes: rising when an answer is ready, falling when it waits for the user. */
export function chime(kind: "done" | "ask") {
  try {
    audio ??= new AudioContext();
    void audio.resume();
    const notes = kind === "done" ? [523.25, 783.99] : [659.25, 493.88];
    notes.forEach((frequency, index) => {
      const at = audio!.currentTime + index * 0.11;
      const note = audio!.createOscillator();
      const volume = audio!.createGain();
      note.frequency.value = frequency;
      volume.gain.setValueAtTime(0, at);
      volume.gain.linearRampToValueAtTime(0.07, at + 0.015);
      volume.gain.exponentialRampToValueAtTime(0.0001, at + 0.45);
      note.connect(volume).connect(audio!.destination);
      note.start(at);
      note.stop(at + 0.5);
    });
  } catch {
    /* no sound output */
  }
}
