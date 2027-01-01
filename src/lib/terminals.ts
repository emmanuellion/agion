import { Channel } from "@tauri-apps/api/core";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { api, errorMessage } from "./api";

/** A terminal, kept with its text while its conversation or its panel is hidden. */
export interface OpenTerminal {
  term: Terminal;
  fit: FitAddon;
  box: HTMLDivElement;
  /** Told when the shell ends by itself, by the panel showing it. */
  onEnd?: () => void;
  /** Told when the clipboard refused the selection, by the panel showing it. */
  onCopyRefused?: () => void;
}

const open = new Map<string, OpenTerminal>();

function theme() {
  const style = getComputedStyle(document.documentElement);
  const color = (name: string) => style.getPropertyValue(name).trim();
  return {
    background: color("--bg"),
    foreground: color("--text"),
    cursor: color("--accent"),
    cursorAccent: color("--bg"),
    selectionBackground: color("--surface-strong"),
  };
}

/** The terminal of a conversation, shown in `host`; started when it has none. */
export function showTerminal(sessionId: string, host: HTMLElement): OpenTerminal {
  const known = open.get(sessionId);
  if (known) {
    host.append(known.box);
    known.term.options.theme = theme();
    known.fit.fit();
    return known;
  }

  const term = new Terminal({
    fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--mono"),
    fontSize: 13,
    scrollback: 5000,
    // The colours a program picks for a dark background stay readable on a light one.
    minimumContrastRatio: 4.5,
    windowsPty: navigator.userAgent.includes("Windows") ? { backend: "conpty" } : undefined,
    theme: theme(),
  });
  const fit = new FitAddon();
  const box = document.createElement("div");
  box.className = "terminal__box";
  const entry: OpenTerminal = { term, fit, box };
  open.set(sessionId, entry);
  host.append(box);
  term.loadAddon(fit);
  term.open(box);
  fit.fit();

  term.attachCustomKeyEventHandler((event) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey) return true;
    const key = event.key.toLowerCase();
    // Shows or hides the terminal: left to the app.
    if (key === "j") return false;
    // Goes to the next conversation: left to the app.
    if (key === "tab") return false;
    // Left to the browser, which pastes.
    if (key === "v") return false;
    if (key === "c" && term.hasSelection()) {
      if (event.type === "keydown") {
        event.preventDefault();
        // Refused, the selection stays: it can be copied again.
        void navigator.clipboard.writeText(term.getSelection()).then(
          () => term.clearSelection(),
          () => entry.onCopyRefused?.(),
        );
      }
      return false;
    }
    return true;
  });

  // One at a time: two keys sent together could arrive in the wrong order.
  let sent = Promise.resolve();
  term.onData((text) => {
    sent = sent.then(() => api.terminalWrite(sessionId, text)).catch(() => undefined);
  });
  term.onResize(({ cols, rows }) => {
    void api.terminalResize(sessionId, cols, rows).catch(() => undefined);
  });

  const output = new Channel<ArrayBuffer>();
  output.onmessage = (data) => {
    if (data.byteLength > 0) return term.write(new Uint8Array(data));
    forget(sessionId, entry);
    entry.onEnd?.();
  };
  api.terminalOpen(sessionId, term.cols, term.rows, output).catch((cause) => {
    term.write(errorMessage(cause));
    // The next opening starts again.
    if (open.get(sessionId) === entry) open.delete(sessionId);
  });
  return entry;
}

function forget(sessionId: string, entry: OpenTerminal) {
  if (open.get(sessionId) === entry) open.delete(sessionId);
  entry.box.remove();
  entry.term.dispose();
}

/** Ends the shell and what runs in it. */
export function endTerminal(sessionId: string) {
  const entry = open.get(sessionId);
  if (entry) forget(sessionId, entry);
  void api.terminalClose(sessionId).catch(() => undefined);
}

// The theme changes while terminals are open.
new MutationObserver(() => {
  for (const { term } of open.values()) term.options.theme = theme();
}).observe(document.documentElement, { attributeFilter: ["data-theme", "data-palette"] });
