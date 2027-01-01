import type { ApiProfile } from "./types";

/** A service: picking it fills the technical fields of a profile, its headers included. */
export interface Service extends Partial<ApiProfile> {
  name: string;
  base_url: string;
  /** One account for the models of many makers. PROVIDER_HOSTS in config.rs holds the same. */
  reseller?: boolean;
  /** Page where the user creates a key. */
  keys?: string;
  /** Headers it accepts without asking for them; an empty value is for the user to fill. */
  optional?: Record<string, string>;
}

export const PRESETS: Service[] = [
  {
    name: "DeepSeek",
    base_url: "https://api.deepseek.com",
    model: "deepseek-flash",
    context_window: 1_000_000,
    keep_reasoning: true,
    keys: "https://platform.deepseek.com/api_keys",
  },
  {
    name: "OpenAI",
    base_url: "https://api.openai.com/v1",
    keys: "https://platform.openai.com/api-keys",
    optional: { "OpenAI-Organization": "", "OpenAI-Project": "" },
  },
  {
    name: "Anthropic",
    base_url: "https://api.anthropic.com/v1",
    keys: "https://platform.claude.com/settings/keys",
    // Its list of models refuses the key as a bearer token.
    headers: { "x-api-key": "{key}", "anthropic-version": "2023-06-01" },
  },
  {
    name: "OpenRouter",
    reseller: true,
    base_url: "https://openrouter.ai/api/v1",
    keys: "https://openrouter.ai/keys",
    optional: { "HTTP-Referer": "", "X-OpenRouter-Title": "" },
  },
  {
    name: "Mistral",
    base_url: "https://api.mistral.ai/v1",
    keys: "https://console.mistral.ai/api-keys",
  },
  {
    name: "CommandCode",
    reseller: true,
    base_url: "https://api.commandcode.ai/provider/v1",
    keys: "https://commandcode.ai/studio",
    headers: { "CommandCode-Session-Id": "{conversation}" },
  },
  // Two accounts behind one key: the subscription, then the balance and the free models.
  // Agion adds the header of the conversation by itself.
  {
    name: "OpenCode Go",
    reseller: true,
    base_url: "https://opencode.ai/inference/go/v1",
    keys: "https://opencode.ai/auth",
  },
  {
    name: "OpenCode",
    reseller: true,
    base_url: "https://opencode.ai/inference/v1",
    keys: "https://opencode.ai/auth",
  },
  {
    name: "xAI (Grok)",
    base_url: "https://api.grok.com/v1",
    keys: "https://console.x.ai",
    // This one and the next: the same server for a whole conversation, whose cache is reused.
    headers: { "x-grok-conv-id": "{conversation}" },
  },
  {
    name: "Fireworks",
    reseller: true,
    base_url: "https://api.fireworks.ai/inference/v1",
    keys: "https://app.fireworks.ai/settings/users/api-keys",
    headers: { "x-session-affinity": "{conversation}" },
  },
  {
    name: "Hugging Face",
    reseller: true,
    base_url: "https://router.huggingface.co/v1",
    keys: "https://huggingface.co/settings/tokens",
    optional: { "X-HF-Bill-To": "" },
  },
  {
    name: "Azure OpenAI",
    base_url: "https://RESSOURCE.openai.azure.com/openai/v1",
    headers: { "api-key": "{key}" },
  },
  {
    name: "Cloudflare Workers AI",
    reseller: true,
    base_url: "https://api.cloudflare.com/client/v4/accounts/COMPTE/ai/v1",
    headers: { "x-session-affinity": "{conversation}" },
  },
  {
    name: "Ollama",
    base_url: "http://127.0.0.1:11434/v1",
    context_window: 32_000,
  },
  {
    name: "LM Studio",
    base_url: "http://127.0.0.1:1234/v1",
    context_window: 32_000,
  },
  {
    name: "llama.cpp",
    base_url: "http://127.0.0.1:8080/v1",
    context_window: 32_000,
  },
  {
    name: "vLLM",
    base_url: "http://127.0.0.1:8000/v1",
    context_window: 32_000,
  },
];

export const BLANK: ApiProfile = {
  id: "",
  name: "Nouvelle API",
  base_url: "",
  api_key: "",
  model: "",
  context_window: 128_000,
  keep_reasoning: false,
  drop_reasoning: false,
  text_only: false,
  max_steps: 0,
  max_tokens: 0,
  headers: {},
  messages_api: false,
  responses_api: false,
  models: null,
  config_dir: "",
};

export const BLANK_PROVIDER: ApiProfile = { ...BLANK, name: "Nouveau provider", models: [] };

/** An address with a part only the user knows (RESSOURCE, COMPTE). */
export const incomplete = (url: string) => /\b(RESSOURCE|COMPTE)\b/.test(url);

/** The service behind an address, also once its own part is filled in. */
export function serviceAt(url: string): Service | undefined {
  return PRESETS.find((preset) => {
    const pattern = preset.base_url
      .replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
      .replace(/RESSOURCE|COMPTE/, "[^/.]+");
    return new RegExp(`^${pattern}/*$`, "i").test(url.trim());
  });
}

/** The host of an address, or the text itself while it is being typed. */
export function host(url: string): string {
  try {
    return new URL(url).host;
  } catch {
    return url;
  }
}
