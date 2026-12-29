import { useState } from "react";
import { BookOpen } from "lucide-react";
import type { McpPrompt, McpResource } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { Dialog } from "../ui/Dialog";
import { Menu } from "../ui/Menu";

interface Props {
  /** Text of the prompt picked, to add to the message being written. */
  onInsert: (text: string) => void;
  /** A resource picked, as a file to join: its name and its content in base64. */
  onAttach: (name: string, data: string) => void;
  onError: (message: string) => void;
}

/** What the servers offer the user. */
interface Found {
  prompts: McpPrompt[];
  resources: McpResource[];
  errors: string[];
}

/**
 * What the MCP servers offer the user. A prompt: pick one, fill what it asks
 * for, and its text lands in the message, to read and change before sending.
 * A resource: pick one, and it is joined to the message like a file.
 */
export function PromptPicker({ onInsert, onAttach, onError }: Props) {
  /** Null while the servers are being asked. */
  const [found, setFound] = useState<Found | null>(null);
  const [asking, setAsking] = useState<McpPrompt | null>(null);

  // Asked at each opening: a server just added or signed in shows up at once.
  const load = () => {
    setFound(null);
    Promise.all([api.mcpListPrompts(), api.mcpListResources()])
      .then(([prompts, resources]) =>
        setFound({
          prompts: prompts.prompts,
          resources: resources.resources,
          // A server that fails says so to both questions: once is enough.
          errors: [...new Set([...prompts.errors, ...resources.errors])].map(told),
        }),
      )
      .catch((cause) => setFound({ prompts: [], resources: [], errors: [errorMessage(cause)] }));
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

  const attach = (resource: McpResource) =>
    api
      .mcpReadResource(resource.server, resource.uri, resource.title)
      .then((file) => onAttach(file.name, file.data))
      .catch((cause) => onError(errorMessage(cause)));

  const prompts = found?.prompts ?? [];
  const resources = found?.resources ?? [];
  const errors = found?.errors ?? [];
  return (
    <>
      <Menu
        label="Prompts et ressources des serveurs MCP"
        items={[
          ...prompts.map((prompt, index) => ({
            id: `p${index}`,
            label: prompt.title,
            badge: `${prompt.server} · prompt`,
            description: prompt.description || undefined,
          })),
          ...resources.map((resource, index) => ({
            id: `r${index}`,
            label: resource.title,
            badge: `${resource.server} · ressource`,
            description: resource.description || undefined,
          })),
        ]}
        onSelect={(id) => {
          const index = Number(id.slice(1));
          if (id.startsWith("r")) return void attach(resources[index]);
          const prompt = prompts[index];
          if (prompt.arguments.length > 0) setAsking(prompt);
          else void insert(prompt, {});
        }}
        onOpen={load}
        empty={
          found ? "Tes serveurs MCP ne proposent ni prompt ni ressource." : "Lecture des serveurs…"
        }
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
        MCP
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
export function PromptArguments({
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
