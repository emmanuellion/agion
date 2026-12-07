import { useState } from "react";
import { BookOpen } from "lucide-react";
import type { McpPrompt, McpPrompts } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { Dialog } from "../ui/Dialog";
import { Menu } from "../ui/Menu";

interface Props {
  /** Text of the prompt picked, to add to the message being written. */
  onInsert: (text: string) => void;
  onError: (message: string) => void;
}

/**
 * Prompts offered by the MCP servers: pick one, fill what it asks for, and its
 * text lands in the message, to read and change before sending.
 */
export function PromptPicker({ onInsert, onError }: Props) {
  /** Null while the servers are being asked. */
  const [found, setFound] = useState<McpPrompts | null>(null);
  const [asking, setAsking] = useState<McpPrompt | null>(null);

  // Asked at each opening: a server just added or signed in shows up at once.
  const load = () => {
    setFound(null);
    api
      .mcpListPrompts()
      .then(setFound)
      .catch((cause) => setFound({ prompts: [], errors: [errorMessage(cause)] }));
  };

  const insert = async (prompt: McpPrompt, values: Record<string, string>) => {
    try {
      onInsert(await api.mcpGetPrompt(prompt.server, prompt.name, values));
      return true;
    } catch (cause) {
      onError(errorMessage(cause));
      return false;
    }
  };

  const errors = found?.errors ?? [];
  return (
    <>
      <Menu
        label="Prompts des serveurs MCP"
        items={(found?.prompts ?? []).map((prompt, index) => ({
          id: String(index),
          label: prompt.title,
          badge: prompt.server,
          description: prompt.description || undefined,
        }))}
        onSelect={(index) => {
          const prompt = found?.prompts[Number(index)];
          if (!prompt) return;
          if (prompt.arguments.length > 0) setAsking(prompt);
          else void insert(prompt, {});
        }}
        onOpen={load}
        empty={found ? "Tes serveurs MCP ne proposent aucun prompt." : "Lecture des prompts…"}
        footer={
          errors.length > 0
            ? () => (
                <span className="menu__errors" role="status">
                  {errors.join(" ")}
                </span>
              )
            : undefined
        }
      >
        <BookOpen size={13} aria-hidden />
        Prompts
      </Menu>
      {asking && (
        <PromptArguments
          prompt={asking}
          onSubmit={(values) => insert(asking, values)}
          onClose={() => setAsking(null)}
        />
      )}
    </>
  );
}

/** What a prompt needs before its server can write it. */
function PromptArguments({
  prompt,
  onSubmit,
  onClose,
}: {
  prompt: McpPrompt;
  /** True once the text is in the message. */
  onSubmit: (values: Record<string, string>) => Promise<boolean>;
  onClose: () => void;
}) {
  const [values, setValues] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const missing = prompt.arguments.some(
    (argument) => argument.required && !values[argument.name]?.trim(),
  );

  const submit = async () => {
    setBusy(true);
    // An argument left empty is not sent: the server uses its own default.
    const filled = Object.fromEntries(Object.entries(values).filter(([, value]) => value.trim()));
    if (await onSubmit(filled)) onClose();
    else setBusy(false);
  };

  return (
    <Dialog label={`Prompt « ${prompt.title} »`} onClose={onClose} className="project">
      <h2>{prompt.title}</h2>
      {prompt.description && <p className="project__lead">{prompt.description}</p>}
      <form
        className="prompt-form"
        onSubmit={(event) => {
          event.preventDefault();
          if (!missing && !busy) void submit();
        }}
      >
        {prompt.arguments.map((argument, index) => (
          <label className="field" key={argument.name}>
            <span className="field__label">
              {argument.name}
              {!argument.required && " (facultatif)"}
            </span>
            <input
              value={values[argument.name] ?? ""}
              data-autofocus={index === 0 ? "" : undefined}
              onChange={(event) =>
                setValues((current) => ({ ...current, [argument.name]: event.target.value }))
              }
            />
            {argument.description && <span className="hint">{argument.description}</span>}
          </label>
        ))}
        <div className="dialog__actions">
          <button type="button" className="button" onClick={onClose}>
            Annuler
          </button>
          <button type="submit" className="button button--primary" disabled={missing || busy}>
            Ajouter au message
          </button>
        </div>
      </form>
    </Dialog>
  );
}
