import { useEffect, useRef } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Paperclip } from "lucide-react";
import type { ApiProbe, Attachment, Config, SettingsTab } from "../../lib/types";
import { cn } from "../../lib/format";
import {
  AgentOptions,
  Attachments,
  ComposerNotes,
  ContextRing,
  ModelMenu,
  SendButtons,
  type ModelChoice,
} from "./ComposerParts";
import { PromptPicker } from "./PromptPicker";

export type { ModelChoice };

interface Props {
  value: string;
  onChange: (value: string) => void;
  onSend: () => void;
  onStop: () => void;
  running: boolean;
  /** Why sending is impossible right now, shown as the placeholder. */
  blocked: string | null;
  /** Setup problem with its fix, shown on top of the box it blocks. */
  notice: { text: string; action: string; run: () => void } | null;
  config: Config;
  onAgentChange: (patch: Partial<Config["agent"]>) => void;
  /** Models offered by each API profile, keyed by profile id. */
  apiModels: Record<string, ApiProbe>;
  /** Null selects the local model. */
  onModelChange: (choice: ModelChoice | null) => void;
  onOpenSettings: (tab: SettingsTab) => void;
  /** Prompt size of the last request against the context budget. */
  context: { tokens: number; budget: number } | null;
  /** Conversation generating elsewhere when no other run can start: sending waits for it. */
  elsewhere: { id: string; title: string } | null;
  /** Messages written during the run, which it has not taken yet. */
  queued?: string[];
  onOpenSession: (id: string) => void;
  /** Files joined to the next message, already copied next to the conversation. */
  attachments: Attachment[];
  /** Paths chosen in the file picker. */
  onAttachFiles: (paths: string[]) => void;
  /** Content pasted from the clipboard, or read from an MCP resource, in base64. */
  onAttachData: (name: string, base64: string) => void;
  onRemoveAttachment: (path: string) => void;
  /** Files are dragged over the window: the box shows where they will land. */
  dropping: boolean;
  /** A failure to show the user, outside the composer. */
  onError: (message: string) => void;
}

/** A pasted file's bytes in base64, without the data URL prefix. */
function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(file);
  });
}

export function Composer({
  value,
  onChange,
  onSend,
  onStop,
  running,
  blocked,
  notice,
  config,
  apiModels,
  onAgentChange,
  onModelChange,
  onOpenSettings,
  context,
  elsewhere,
  queued = [],
  onOpenSession,
  attachments,
  onAttachFiles,
  onAttachData,
  onRemoveAttachment,
  dropping,
  onError,
}: Props) {
  const input = useRef<HTMLTextAreaElement>(null);
  const filled = value.trim().length > 0 || attachments.length > 0;
  // During its own run the conversation takes messages for the next step, whatever runs elsewhere.
  const canSend = !blocked && (running || !elsewhere) && filled;

  const pick = async () => {
    const picked = await open({ multiple: true, directory: false });
    const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
    if (paths.length > 0) onAttachFiles(paths);
  };

  useEffect(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 240)}px`;
  }, [value]);

  useEffect(() => {
    if (running) return;
    // Never steal the focus from another field or from an open dialog.
    const active = document.activeElement;
    if (active && active !== document.body) return;
    if (document.querySelector('[role="dialog"]')) return;
    input.current?.focus();
  }, [running, blocked]);

  return (
    <div className="composer">
      <ComposerNotes
        notice={notice}
        queued={queued}
        // Its own run already shows on screen: only a run elsewhere is worth a line.
        elsewhere={running ? null : elsewhere}
        onOpenSession={onOpenSession}
      />
      <div className={cn("composer__box", blocked && "is-blocked", dropping && "is-dropping")}>
        {dropping && <div className="composer__drop">Dépose les fichiers pour les joindre</div>}
        <Attachments files={attachments} onRemove={onRemoveAttachment} />
        <textarea
          ref={input}
          value={value}
          rows={1}
          placeholder={placeholderFor(notice !== null, blocked, running)}
          aria-label="Message"
          onChange={(event) => onChange(event.target.value)}
          onPaste={(event) => {
            // Copied text pastes as usual; a copied file or screenshot is joined instead.
            const files = Array.from(event.clipboardData.files);
            if (files.length === 0) return;
            event.preventDefault();
            for (const file of files) {
              const name = file.name || `capture-${Date.now()}.${file.type.split("/")[1] || "png"}`;
              void readBase64(file).then((data) => onAttachData(name, data));
            }
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
              event.preventDefault();
              if (canSend) onSend();
            }
          }}
        />
        <div className="composer__bar">
          <div className="composer__options">
            <button
              type="button"
              className="menu__trigger composer__attach"
              onClick={() => void pick()}
              title="Joindre des fichiers. Tu peux aussi les glisser ou coller une capture."
              aria-label="Joindre des fichiers"
            >
              <Paperclip size={14} aria-hidden />
            </button>
            {config.tools.mcp_servers.some((server) => server.enabled) && (
              <PromptPicker
                onInsert={(text) => {
                  onChange(value.trim() ? `${value.trimEnd()}\n\n${text}` : text);
                  input.current?.focus();
                }}
                onAttach={onAttachData}
                onError={onError}
              />
            )}
            <AgentOptions agent={config.agent} onChange={onAgentChange} disabled={running} />
          </div>
          <div className="composer__right">
            {context && <ContextRing context={context} />}
            <ModelMenu
              config={config}
              apiModels={apiModels}
              onModelChange={onModelChange}
              onOpenSettings={onOpenSettings}
              disabled={running}
            />
            <SendButtons
              running={running}
              filled={filled}
              canSend={canSend}
              onSend={onSend}
              onStop={onStop}
            />
          </div>
        </div>
      </div>
    </div>
  );
}

/** The notice above the box already says why sending is blocked: the placeholder would only repeat it. */
function placeholderFor(noticed: boolean, blocked: string | null, running: boolean): string {
  if (blocked && !noticed) return blocked;
  return running
    ? "Écris à l'agent sans attendre : il lira ton message à sa prochaine étape"
    : "Décris ce que l'agent doit faire";
}
