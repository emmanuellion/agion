import { useState } from "react";
import type { WebProvider } from "../../lib/types";
import {
  Field,
  LinesField,
  NumberField,
  Section,
  Toggle,
  patchTools,
  type TabProps,
} from "./fields";

export function WebTab({ draft, update, expert }: TabProps) {
  const tools = draft.tools;
  // Keys already filled in stay visible: they are used when the chosen service fails.
  const [others, setOthers] = useState(
    Boolean(tools.brave_api_key || tools.tavily_api_key || tools.searxng_url),
  );
  const shown = (provider: WebProvider) => others || tools.web_provider === provider;
  const set = (patch: Partial<typeof tools>) => patchTools(update, patch);

  return (
    <>
      <Section
        title="Accès au web"
        description="Le model traite ce qu'il lit sur le web comme une donnée, jamais comme une instruction."
      >
        <Toggle
          checked={tools.search_enabled}
          onChange={(search_enabled) => set({ search_enabled })}
          label="Recherche sur le web"
        />
        <Toggle
          checked={tools.fetch_enabled}
          onChange={(fetch_enabled) => set({ fetch_enabled })}
          label="Lecture de pages et téléchargement"
          description="Les adresses locales et privées sont toujours refusées."
        />
      </Section>

      <Section
        title="Moteur de recherche"
        description="Si le moteur choisi ne répond pas, Agion essaie les autres : ceux dont la clé ou l'adresse est remplie, puis DuckDuckGo et Bing, sans clé (sauf si tu as choisi SearXNG)."
      >
        <div className="grid">
          <Field label="Moteur" wide={!expert}>
            <select
              value={tools.web_provider}
              onChange={(event) => set({ web_provider: event.target.value as WebProvider })}
            >
              <option value="duckduckgo">DuckDuckGo, sans clé</option>
              <option value="brave">Brave Search</option>
              <option value="tavily">Tavily</option>
              <option value="searxng">SearXNG, hébergé par toi</option>
            </select>
          </Field>
          {expert && (
            <NumberField
              label="Résultats par recherche"
              value={tools.max_results}
              min={1}
              max={10}
              onChange={(max_results) => set({ max_results })}
            />
          )}
          {shown("brave") && (
            <Field label="API key Brave Search" wide>
              <input
                type="password"
                value={tools.brave_api_key}
                autoComplete="off"
                onChange={(event) => set({ brave_api_key: event.target.value })}
              />
            </Field>
          )}
          {shown("tavily") && (
            <Field label="API key Tavily" wide>
              <input
                type="password"
                value={tools.tavily_api_key}
                autoComplete="off"
                onChange={(event) => set({ tavily_api_key: event.target.value })}
              />
            </Field>
          )}
          {shown("searxng") && (
            <Field label="Adresse de SearXNG" wide>
              <input
                value={tools.searxng_url}
                placeholder="http://localhost:8080"
                spellCheck={false}
                onChange={(event) => set({ searxng_url: event.target.value })}
              />
            </Field>
          )}
          {!others && (
            <button type="button" className="button" onClick={() => setOthers(true)}>
              Ajouter un moteur de secours
            </button>
          )}
        </div>
      </Section>

      {expert && (
        <Section
          title="Domaines autorisés"
          description="Limite la lecture de pages et les téléchargements à ces sites."
        >
          <LinesField
            label="Domaines"
            hint="Un domaine par ligne, sous-domaines compris. Vide : tous les domaines publics."
            value={tools.allowed_domains}
            placeholder="wikipedia.org"
            onChange={(allowed_domains) => set({ allowed_domains })}
          />
        </Section>
      )}
    </>
  );
}
