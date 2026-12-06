import { open } from "@tauri-apps/plugin-dialog";
import type { ApprovalMode, ReasoningEffort } from "../../lib/types";
import { cn } from "../../lib/format";
import {
  LinesField,
  NumberField,
  Section,
  Segmented,
  Toggle,
  patchAgent,
  type TabProps,
} from "./fields";

const APPROVALS: Array<{ id: ApprovalMode; title: string; description: string }> = [
  {
    id: "auto_safe",
    title: "Valider les modifications",
    description:
      "L'agent lit et cherche librement. Il attend ton accord pour écrire, supprimer ou lancer une commande.",
  },
  {
    id: "always_ask",
    title: "Tout valider",
    description: "Chaque appel d'outil attend ton accord, même une simple lecture.",
  },
  {
    id: "auto_all",
    title: "Sans validation",
    description: "L'agent agit seul. À réserver à un dossier que tu peux perdre.",
  },
];

const EFFORTS: Array<{ id: ReasoningEffort; label: string }> = [
  { id: "none", label: "Aucune" },
  { id: "low", label: "Légère" },
  { id: "medium", label: "Moyenne" },
  { id: "high", label: "Poussée" },
];

export function AgentTab({ draft, update, expert }: TabProps) {
  const agent = draft.agent;
  const set = (patch: Partial<typeof agent>) => patchAgent(update, patch);

  const pickWorkspace = async () => {
    const picked = await open({ multiple: false, directory: true });
    if (typeof picked === "string") set({ workspace: picked });
  };

  return (
    <>
      <Section
        title="Consignes personnelles"
        description="Ajoutées à chaque conversation : qui tu es, ce que tu fais, comment tu veux qu'on te réponde. Un projet peut en ajouter d'autres."
      >
        <textarea
          rows={5}
          maxLength={8000}
          value={agent.custom_instructions}
          aria-label="Consignes personnelles"
          placeholder="Je suis comptable dans une PME. Réponds en français, court, avec des tableaux quand il y a des chiffres."
          onChange={(event) => set({ custom_instructions: event.target.value })}
        />
      </Section>

      <Section
        title="Espace de travail"
        description="Dossier par défaut des nouvelles conversations. Chacune peut choisir le sien dans la barre du haut."
      >
        <div className="field-row">
          <input
            value={agent.workspace}
            aria-label="Espace de travail"
            spellCheck={false}
            onChange={(event) => set({ workspace: event.target.value })}
          />
          <button type="button" className="button" onClick={() => void pickWorkspace()}>
            Choisir
          </button>
        </div>
        {expert && (
          <>
            <LinesField
              label="Autres dossiers accessibles"
              hint="Un chemin absolu par ligne. Les validations s'y appliquent comme ailleurs."
              value={agent.extra_allowed_paths}
              placeholder="/Users/moi/Projets"
              onChange={(extra_allowed_paths) => set({ extra_allowed_paths })}
            />
            <Toggle
              checked={agent.allow_outside_workspace}
              onChange={(allow_outside_workspace) => set({ allow_outside_workspace })}
              label="Autoriser tout l'ordinateur"
              description="L'agent peut viser n'importe quel chemin. Chaque accès hors de l'espace de travail demande quand même ton accord."
            />
          </>
        )}
      </Section>

      <Section
        title="Validation des actions"
        description="Ce choix se change aussi sous la zone de saisie, pendant une conversation."
      >
        <div className="options" role="radiogroup" aria-label="Validation des actions">
          {APPROVALS.map((mode) => (
            <button
              type="button"
              key={mode.id}
              role="radio"
              aria-checked={agent.approval_mode === mode.id}
              className={cn("option", agent.approval_mode === mode.id && "is-selected")}
              onClick={() => set({ approval_mode: mode.id })}
            >
              <span className="option__radio" aria-hidden />
              <span>
                <span className="option__title">{mode.title}</span>
                <span className="hint">{mode.description}</span>
              </span>
            </button>
          ))}
        </div>
      </Section>

      <Section
        title="Comportement"
        description="Une réflexion plus poussée améliore les tâches complexes et ralentit les réponses."
      >
        <div className="field">
          <span className="field__label">Réflexion avant de répondre</span>
          <Segmented
            label="Réflexion avant de répondre"
            value={agent.reasoning_effort}
            options={EFFORTS}
            onChange={(reasoning_effort) => set({ reasoning_effort })}
          />
        </div>
        <div className="grid">
          <NumberField
            label="Étapes par message"
            hint="Nombre maximum d'allers-retours entre le modèle et ses outils."
            value={agent.max_steps}
            min={1}
            max={100}
            onChange={(max_steps) => set({ max_steps })}
          />
          <div className="field">
            <span className="field__label">Longueur d'une réponse</span>
            <Segmented
              label="Longueur d'une réponse"
              value={agent.max_tokens === 0 ? "auto" : "fixed"}
              options={[
                { id: "auto", label: "Automatique" },
                { id: "fixed", label: "Fixe" },
              ]}
              onChange={(mode) => {
                if (mode === "auto") set({ max_tokens: 0 });
                else if (agent.max_tokens === 0) set({ max_tokens: 16_384 });
              }}
            />
            {agent.max_tokens === 0 ? (
              <span className="hint">
                Modèle local : un quart du contexte, pour écrire des fichiers entiers. API : 12,8 %
                du contexte, comme Claude, et au moins 4096.
              </span>
            ) : (
              <input
                type="number"
                aria-label="Longueur d'une réponse en tokens"
                value={agent.max_tokens}
                min={64}
                max={128_000}
                step={256}
                onChange={(event) => set({ max_tokens: Number(event.target.value) })}
              />
            )}
          </div>
          {expert && (
            <>
              <NumberField
                label="Température"
                hint="Basse : appels d'outils plus fiables. Haute : texte plus varié."
                value={agent.temperature}
                min={0}
                max={2}
                step={0.05}
                onChange={(temperature) => set({ temperature })}
              />
              <NumberField
                label="Top-p"
                value={agent.top_p}
                min={0.01}
                max={1}
                step={0.01}
                onChange={(top_p) => set({ top_p })}
              />
              <NumberField
                label="Taille d'un résultat d'outil"
                hint="En caractères. Au-delà, le résultat est raccourci avant d'être rendu au modèle."
                value={agent.max_tool_output_chars}
                min={1000}
                max={200_000}
                step={1000}
                onChange={(max_tool_output_chars) => set({ max_tool_output_chars })}
              />
            </>
          )}
        </div>
        {expert && (
          <>
            <Toggle
              checked={agent.preserve_reasoning}
              onChange={(preserve_reasoning) => set({ preserve_reasoning })}
              label="Renvoyer la réflexion au modèle"
              description="Le modèle relit ses réflexions précédentes. Meilleure continuité, contexte rempli plus vite."
            />
            <Toggle
              checked={agent.structured_tools}
              onChange={(structured_tools) => set({ structured_tools })}
              label="Appels d'outils contraints par grammaire"
              description="Modèle local seulement. Force des appels en JSON valide quand le modèle gère mal le format d'appel natif."
            />
          </>
        )}
      </Section>
    </>
  );
}
