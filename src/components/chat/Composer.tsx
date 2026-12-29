import { useCallback, useEffect, useRef, useState } from "react";
import { Paperclip } from "lucide-react";
import type {
  ApiProbe,
  Attachment,
  Config,
  McpPrompt,
  McpResource,
  ModelCandidate,
  SettingsTab,
  Skill,
} from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { cn } from "../../lib/format";
import { told } from "../../lib/i18n";
import { effortsOf } from "../../lib/efforts";
import { useDictation } from "../../hooks/useDictation";
import type { ModelChoice } from "../../lib/models";
import {
  ApprovalMenu,
  Attachments,
  CompactMenu,
  ComposerNotes,
  EffortMenu,
  ModelMenu,
  SendButtons,
  StatusLine,
} from "./ComposerParts";
import { DictationBar, MicButton } from "./DictationBar";
import { PromptArguments } from "./PromptPicker";
import { SlashMenu, type SlashItem } from "./SlashMenu";

interface Props {
  value: string;
  onChange: (value: string) => void;
  onSend: () => void;
  onStop: () => void;
  running: boolean;
  /** False for the one of the conversations side by side without the focus: it never takes it. */
  focused?: boolean;
  /** Why sending is impossible right now, shown as the placeholder. */
  blocked: string | null;
  /** A free talk: nothing to have done, something to say. */
  chat?: boolean;
  /** What the conversation aims at, set with `/goal`. */
  goal?: string | null;
  /** Shows the other models that got the same request, when there are some. */
  onShowComparison?: () => void;
  onClearGoal?: () => void;
  /** Conversation whose folder the joined files belong to. */
  sessionId?: string | null;
  /** Folder the agent works in; null for a free talk. */
  workspace?: string | null;
  /** Title of the conversation, once it has one of its own. */
  title?: string | null;
  /** Setup problem with its fix, shown on top of the box it blocks. */
  notice: { text: string; action: string; run: () => void } | null;
  /** The settings, with the model and the effort of this conversation. */
  config: Config;
  onAgentChange: (patch: Partial<Config["agent"]>) => void;
  /** Models offered by each API profile, keyed by profile id. */
  apiModels: Record<string, ApiProbe>;
  /** Model files found on this computer. */
  localModels: ModelCandidate[];
  onModelChange: (choice: ModelChoice) => void;
  /** Summarises the conversation for a model. Undefined while there is nothing to summarise. */
  onCompact?: (choice: ModelChoice) => void;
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
  focused = true,
  blocked,
  chat = false,
  goal = null,
  onShowComparison,
  onClearGoal,
  sessionId = null,
  workspace = null,
  title = null,
  notice,
  config,
  apiModels,
  localModels,
  onAgentChange,
  onModelChange,
  onCompact,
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
  // Dictation: the voice becomes text at the end of what is already written.
  const insertDictation = useCallback(
    (text: string) => {
      const clean = text.trim();
      if (!clean) return;
      const next = value && !/\s$/.test(value) ? `${value} ${clean}` : `${value}${clean}`;
      onChange(next);
      requestAnimationFrame(() => {
        const el = input.current;
        if (!el) return;
        el.focus();
        el.setSelectionRange(next.length, next.length);
      });
    },
    [value, onChange],
  );
  const dictation = useDictation(config.ui.voice_language, insertDictation, onError);
  const dictating = dictation.phase !== "idle";
  // While the user speaks, Enter stops the dictation and Escape gives it up,
  // wherever the focus is: the box must not send a half-written message.
  useEffect(() => {
    if (dictation.phase !== "recording") return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Enter" && !event.shiftKey && !event.isComposing) {
        event.preventDefault();
        event.stopPropagation();
        void dictation.stop();
      } else if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        dictation.cancel();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [dictation.phase, dictation.stop, dictation.cancel]);
  // A message that starts with `/`: commands, skills and MCP prompts, picked in a list.
  const slash = /^\/([^\s]*)$/.exec(value);
  const slashQuery = slash?.[1] ?? null;
  const slashOpen = slashQuery !== null;
  const [skills, setSkills] = useState<Skill[] | null>(null);
  const [slashData, setSlashData] = useState<{
    prompts: McpPrompt[];
    resources: McpResource[];
  } | null>(null);
  const [slashIndex, setSlashIndex] = useState(0);
  const [slashClosed, setSlashClosed] = useState(false);
  const [asking, setAsking] = useState<McpPrompt | null>(null);
  const mcpEnabled = config.tools.mcp_servers.some((server) => server.enabled);
  const enabledIds = config.agent.enabled_skills;
  // Read at each opening: a skill can be made or imported in between.
  useEffect(() => {
    if (!slashOpen) return;
    let live = true;
    api.listSkills().then(
      (found) => live && setSkills(found),
      () => live && setSkills((known) => known ?? []),
    );
    return () => {
      live = false;
    };
  }, [slashOpen, enabledIds]);
  useEffect(() => {
    if (!slashOpen || slashData !== null) return;
    let live = true;
    Promise.all([
      mcpEnabled
        ? api
            .mcpListPrompts()
            .then((found) => found.prompts)
            .catch(() => [] as McpPrompt[])
        : Promise.resolve([] as McpPrompt[]),
      mcpEnabled
        ? api
            .mcpListResources()
            .then((found) => found.resources)
            .catch(() => [] as McpResource[])
        : Promise.resolve([] as McpResource[]),
    ]).then(([prompts, resources]) => {
      if (live) setSlashData({ prompts, resources });
    });
    return () => {
      live = false;
    };
  }, [slashOpen, slashData, mcpEnabled]);
  useEffect(() => setSlashIndex(0), [slashQuery]);
  useEffect(() => setSlashClosed(false), [value]);
  const enabledSkills = (skills ?? []).filter((skill) => enabledIds.includes(skill.id));
  const needle = (slashQuery ?? "").toLowerCase();
  const matches = (text: string) => !needle || text.toLowerCase().includes(needle);
  const allSlashItems: SlashItem[] = [
    {
      id: "cmd:goal",
      label: "/goal",
      description: "Fixe l'objectif de la conversation ; /goal off l'efface",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:compare",
      label: "/compare",
      description: "Donne la même demande à plusieurs models et compare leurs réponses",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:compact",
      label: "/compact",
      description: "Résume la conversation pour la raccourcir, avec un focus si tu en donnes un",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:model",
      label: "/model",
      description: "Change le model de cette conversation",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:effort",
      label: "/effort",
      description: "Change l'effort de cette conversation",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:plan",
      label: "/plan",
      description: "Plan mode : l'agent lit et propose, sans rien modifier",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:usage",
      label: "/usage",
      description: "Tokens et coût de la conversation, quota ou crédit du compte",
      source: "Agent",
      kind: "command",
    },
    {
      id: "cmd:help",
      label: "/help",
      description: "Liste les commandes disponibles",
      source: "Agent",
      kind: "command",
    },
    ...enabledSkills.map((skill): SlashItem => ({
      id: `skill:${skill.id}`,
      label: `/${skill.id}`,
      description: told(skill.description),
      source: "Agent",
      kind: "skill",
      skill,
    })),
    ...(slashData?.prompts ?? []).map((prompt): SlashItem => ({
      id: `prompt:${prompt.server}:${prompt.name}`,
      label: prompt.title,
      description: prompt.description,
      source: `MCP ${prompt.server}`,
      kind: "prompt",
      prompt,
    })),
    ...(slashData?.resources ?? []).map((resource): SlashItem => ({
      id: `res:${resource.server}:${resource.uri}`,
      label: resource.title,
      description: resource.description,
      source: `MCP ${resource.server}`,
      kind: "resource",
      resource,
    })),
  ];
  const slashItems = allSlashItems.filter(
    (item) => matches(item.label) || matches(item.description) || matches(item.source),
  );
  const slashShown = slashOpen && !slashClosed && skills !== null && slashData !== null;
  const insertPrompt = async (prompt: McpPrompt, values: Record<string, string>) => {
    try {
      onChange(await api.mcpGetPrompt(prompt.server, prompt.name, values));
      setSlashClosed(true);
      input.current?.focus();
      return true;
    } catch (cause) {
      onError(errorMessage(cause));
      return false;
    }
  };
  const attachResource = async (resource: McpResource) => {
    try {
      const file = await api.mcpReadResource(resource.server, resource.uri, resource.title);
      onAttachData(file.name, file.data);
      onChange("");
      setSlashClosed(true);
    } catch (cause) {
      onError(errorMessage(cause));
    }
  };
  const pickSlash = (item: SlashItem) => {
    if (item.kind === "command") {
      onChange(`${item.label} `);
      setSlashClosed(true);
      input.current?.focus();
      return;
    }
    if (item.kind === "skill" && item.skill) {
      onChange(`/${item.skill.id} `);
      setSlashClosed(true);
      input.current?.focus();
      return;
    }
    if (item.kind === "prompt" && item.prompt) {
      if (item.prompt.arguments.length > 0) {
        setSlashClosed(true);
        setAsking(item.prompt);
      } else void insertPrompt(item.prompt, {});
      return;
    }
    if (item.kind === "resource" && item.resource) void attachResource(item.resource);
  };

  // `@` and the start of a path, just before the caret.
  const [caret, setCaret] = useState(0);
  const at = /(?:^|\s)@([^\s"@]*)$/.exec(value.slice(0, caret));
  const wanted = at && sessionId && workspace ? at[1] : null;
  const [found, setFound] = useState<string[]>([]);
  const [filesClosed, setFilesClosed] = useState(false);
  useEffect(() => setFilesClosed(false), [value]);
  useEffect(() => {
    if (wanted === null || !sessionId) return setFound([]);
    let live = true;
    // After a pause in the typing: each search walks the folder.
    const timer = setTimeout(() => {
      api.findFiles(sessionId, wanted).then(
        (paths) => {
          if (!live) return;
          setFound(paths);
          setSlashIndex(0);
        },
        () => live && setFound([]),
      );
    }, 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [wanted, sessionId]);
  // Nothing found: `@` is also typed for other reasons, the menu stays away.
  const filesShown = wanted !== null && !filesClosed && found.length > 0;
  const fileItems = found.map((path): SlashItem => ({
    id: path,
    label: path.split("/").pop() ?? path,
    description: path,
    source: "",
    kind: "file",
  }));
  const pickFile = (item: SlashItem) => {
    const start = caret - (wanted?.length ?? 0);
    const path = /\s/.test(item.id) ? `"${item.id}"` : item.id;
    const next = start + path.length + 1;
    onChange(`${value.slice(0, start)}${path} ${value.slice(caret).replace(/^ /, "")}`);
    setCaret(next);
    setFound([]);
    // Once the new text is there.
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(next, next);
    });
  };
  const menuShown = filesShown || slashShown;
  const menuItems = filesShown ? fileItems : slashItems;
  const pickItem = filesShown ? pickFile : pickSlash;
  const closeMenu = () => (filesShown ? setFilesClosed(true) : setSlashClosed(true));

  // During its own run the conversation takes messages for the next step, whatever runs elsewhere.
  const canSend = !blocked && (running || !elsewhere) && filled;

  const pick = async () => {
    try {
      const paths = await api.pickFile(null, true);
      if (paths.length > 0) onAttachFiles(paths);
    } catch {
      // Nothing attached: the message can still be sent without files.
    }
  };

  // The box grows with its text, up to a share of the window: a long message
  // must not push the bar out of sight. Read again when the width changes,
  // since the text then wraps on other lines.
  const fit = useCallback(() => {
    const el = input.current;
    if (!el) return;
    el.style.height = "0px";
    const max = Math.min(240, Math.round(window.innerHeight * 0.3));
    el.style.height = `${Math.min(el.scrollHeight, max)}px`;
  }, []);
  useEffect(() => {
    fit();
  }, [value, fit]);
  useEffect(() => {
    const el = input.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth === width) return;
      width = el.clientWidth;
      fit();
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [fit]);

  useEffect(() => {
    if (running || !focused) return;
    // Never steal the focus from another field or from an open dialog.
    const active = document.activeElement;
    if (active && active !== document.body) return;
    if (document.querySelector('[role="dialog"]')) return;
    input.current?.focus();
    // Not when the focus moves: the press that moved it chose where to write.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running, blocked]);

  return (
    <div className="composer">
      <ComposerNotes
        notice={notice}
        queued={queued}
        // Its own run already shows on screen: only a run elsewhere is worth a line.
        elsewhere={running ? null : elsewhere}
        goal={goal}
        onClearGoal={onClearGoal}
        onShowComparison={onShowComparison}
        onOpenSession={onOpenSession}
      />
      {menuShown && (
        <SlashMenu
          files={filesShown}
          query={slashQuery ?? ""}
          items={menuItems}
          active={Math.min(slashIndex, Math.max(0, menuItems.length - 1))}
          onActive={setSlashIndex}
          onPick={pickItem}
        />
      )}
      <div className={cn("composer__box", blocked && "is-blocked", dropping && "is-dropping")}>
        <StatusLine
          model={
            <>
              <ModelMenu
                config={config}
                apiModels={apiModels}
                localModels={localModels}
                onModelChange={onModelChange}
                onOpenSettings={onOpenSettings}
                disabled={running}
              />
              <EffortMenu
                agent={config.agent}
                efforts={effortsOf(config, apiModels)}
                onChange={onAgentChange}
                disabled={running}
              />
            </>
          }
          sessionId={sessionId}
          workspace={workspace}
          revision={running}
          context={context}
          compact={
            onCompact && (
              <CompactMenu
                config={config}
                apiModels={apiModels}
                localModels={localModels}
                onCompact={onCompact}
                disabled={running}
              />
            )
          }
          title={title}
        />
        {dictating && (
          <DictationBar
            phase={dictation.phase}
            partial={dictation.partial}
            analyser={dictation.analyser}
            seconds={dictation.seconds}
            onStop={() => void dictation.stop()}
            onCancel={dictation.cancel}
          />
        )}
        {dropping && <div className="composer__drop">Dépose les fichiers pour les joindre</div>}
        <Attachments files={attachments} sessionId={sessionId} onRemove={onRemoveAttachment} />
        <textarea
          ref={input}
          value={value}
          rows={1}
          placeholder={placeholderFor(notice !== null, blocked, running, chat)}
          aria-label="Message"
          title="Tape / pour appeler un skill, @ pour citer un fichier"
          onChange={(event) => {
            onChange(event.target.value);
            setCaret(event.target.selectionStart);
          }}
          onSelect={(event) => setCaret(event.currentTarget.selectionStart)}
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
            if (menuShown && menuItems.length > 0) {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setSlashIndex((index) => (index + 1) % menuItems.length);
                return;
              }
              if (event.key === "ArrowUp") {
                event.preventDefault();
                setSlashIndex((index) => (index - 1 + menuItems.length) % menuItems.length);
                return;
              }
              if (event.key === "Enter" || (event.key === "Tab" && !event.ctrlKey)) {
                event.preventDefault();
                pickItem(menuItems[Math.min(slashIndex, menuItems.length - 1)]);
                return;
              }
            }
            if (menuShown && event.key === "Escape") {
              event.preventDefault();
              closeMenu();
              return;
            }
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
            {config.ui.voice && (
              <MicButton
                phase={dictation.phase}
                onStart={() => void dictation.start()}
                onStop={() => void dictation.stop()}
              />
            )}
            <ApprovalMenu agent={config.agent} onChange={onAgentChange} disabled={running} />
          </div>
          <div className="composer__right">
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
      {asking && (
        <PromptArguments
          prompt={asking}
          onSubmit={(values) => insertPrompt(asking, values)}
          onClose={() => setAsking(null)}
        />
      )}
    </div>
  );
}

/** The notice above the box already says why sending is blocked: the placeholder would only repeat it. */
function placeholderFor(
  noticed: boolean,
  blocked: string | null,
  running: boolean,
  chat: boolean,
): string {
  if (blocked && !noticed) return blocked;
  return running
    ? "Écris à l'agent sans attendre : il lira ton message à sa prochaine étape"
    : chat
      ? "Écris ton message"
      : "Décris ce que l'agent doit faire";
}
