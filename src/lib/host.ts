/** The interface is in a browser, and Agion on a server: files, programs and windows are not here. */
export const REMOTE: boolean =
  (window as { __TAURI_INTERNALS__?: { remote?: boolean } }).__TAURI_INTERNALS__?.remote === true;
