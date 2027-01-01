import { useState } from "react";
import { Check } from "lucide-react";
import type { ModelCandidate, ServerConfig } from "../../lib/types";
import { api } from "../../lib/api";
import { cn, formatBytes } from "../../lib/format";
import { told } from "../../lib/i18n";
import { Select } from "../ui/Select";
import { Field, LinesField, NumberField, Section, Toggle, type TabProps } from "./fields";
import { LimitsFields } from "./Limits";

interface Props extends TabProps {
  models: ModelCandidate[];
  onRefreshModels: (everywhere?: boolean) => Promise<void>;
  onOpenServer: () => void;
}

/** The model that runs on this computer, and its server. */
export function LocalModel({
  draft,
  update,
  expert,
  models,
  onRefreshModels,
  onOpenServer,
}: Props) {
  const [refreshing, setRefreshing] = useState(false);
  const server = draft.server;
  const setPath = (model_path: string | null) => update((config) => ({ ...config, model_path }));
  const setServer = (patch: Partial<ServerConfig>) =>
    update((config) => ({ ...config, server: { ...config.server, ...patch } }));

  const pickGguf = async (apply: (path: string) => void) => {
    try {
      const [picked] = await api.pickFile(["gguf"], false);
      if (picked) apply(picked);
    } catch {
      // The path can still be typed by hand.
    }
  };
  const browse = () => pickGguf(setPath);
  const refresh = async () => {
    setRefreshing(true);
    await onRefreshModels(true).finally(() => setRefreshing(false));
  };

  return (
    <>
      <Section
        title="Model local"
        description={
          expert
            ? "Un fichier .gguf lancé par llama.cpp sur cet ordinateur. Sur Apple Silicon, préfère la version bf16. Sur processeur seul, une version quantifiée (q5_k_m ou q6_k)."
            : "Un fichier de model (.gguf) qui tourne sur cet ordinateur, sans connexion."
        }
      >
        {models.length > 0 && (
          <ul className="choices">
            {models.map((model) => (
              <li key={model.path}>
                <button
                  type="button"
                  className={cn("choice", draft.model_path === model.path && "is-selected")}
                  onClick={() => setPath(model.path)}
                  title={model.path}
                >
                  <span className="choice__name">{model.name}</span>
                  <span className="choice__meta">
                    {formatBytes(model.size)}, {told(model.source)}
                  </span>
                  {draft.model_path === model.path && <Check size={14} aria-hidden />}
                </button>
              </li>
            ))}
          </ul>
        )}
        <div className="field-row">
          <input
            value={draft.model_path ?? ""}
            placeholder="Chemin du fichier .gguf"
            aria-label="Chemin du model"
            spellCheck={false}
            onChange={(event) => setPath(event.target.value || null)}
          />
          <button type="button" className="button" onClick={() => void browse()}>
            Parcourir
          </button>
          {draft.model_path && (
            <button
              type="button"
              className="button button--quiet-danger"
              onClick={() => setPath(null)}
            >
              Retirer
            </button>
          )}
        </div>
        <p className="hint">
          {models.length === 0 && !draft.model_path && "Aucun .gguf trouvé pour l'instant. "}
          <button
            type="button"
            className="link"
            onClick={() => void refresh()}
            disabled={refreshing}
          >
            {refreshing
              ? "Recherche en cours"
              : "Chercher dans Téléchargements, Bureau et Documents"}
          </button>
        </p>
        {expert && (
          <Field
            label="Lecture d'images (facultatif)"
            hint="Le fichier mmproj-….gguf publié avec un model multimodal. Active le tool view_image, utilise plus de mémoire. Redémarre le serveur après un changement."
            wide
          >
            <div className="field-row">
              <input
                value={server.mmproj}
                placeholder="Chemin du fichier mmproj .gguf"
                spellCheck={false}
                onChange={(event) => setServer({ mmproj: event.target.value })}
              />
              <button
                type="button"
                className="button"
                onClick={() => void pickGguf((mmproj) => setServer({ mmproj }))}
              >
                Parcourir
              </button>
              {server.mmproj && (
                <button
                  type="button"
                  className="button button--quiet-danger"
                  onClick={() => setServer({ mmproj: "" })}
                >
                  Retirer
                </button>
              )}
            </div>
          </Field>
        )}
      </Section>

      <Section
        title="Serveur local"
        description={
          expert
            ? "Ces paramètres sont lus au démarrage du serveur. Redémarre-le après un changement."
            : "Le programme qui fait tourner le model sur cet ordinateur."
        }
      >
        <Toggle
          checked={server.auto_start}
          onChange={(auto_start) => setServer({ auto_start })}
          label="Démarrer le serveur à l'ouverture d'Agion"
        />
        <Field
          label="Décharger le model quand il ne sert pas"
          hint="Libère la mémoire après ce temps sans message. Le model se recharge au message suivant, ce qui prend quelques secondes."
        >
          <Select
            value={server.idle_unload_minutes}
            onChange={(idle_unload_minutes) => setServer({ idle_unload_minutes })}
            // A value saved by hand stays selectable.
            options={[...new Set([0, 5, 15, 30, 60, server.idle_unload_minutes])]
              .sort((a, b) => a - b)
              .map((minutes) => ({
                id: minutes,
                label: minutes === 0 ? "Jamais" : `Après ${minutes} minutes`,
              }))}
          />
        </Field>
        <Toggle
          checked={server.disk_cache}
          onChange={(disk_cache) => setServer({ disk_cache })}
          label="Garder les conversations lues sur le disque"
          description="Après un redémarrage ou une pause, le model reprend une longue conversation sans tout relire. Prend de la place : quelques centaines de Mo par conversation, 10 Go au plus. Ces fichiers contiennent le texte des conversations. Sans effet avec la lecture d'images ou plusieurs requêtes en parallèle."
        />
        <button type="button" className="link" onClick={onOpenServer}>
          Voir l'état et le journal du serveur
        </button>
        {draft.model_path && (
          <LimitsFields
            value={{ ...server, context: server.ctx }}
            onChange={({ context, ...patch }) =>
              setServer(context === undefined ? patch : { ...patch, ctx: context })
            }
            contextHint="En tokens. Plus grand : conversations plus longues, plus de mémoire utilisée. Le serveur redémarre à l'enregistrement."
          />
        )}

        {expert && (
          <>
            <NumberField
              label="Couches sur le GPU"
              hint="Réglé à l'import selon le fichier. 0 calcule tout sur le processeur, 99 tout sur le GPU. Certains models quantifiés ne démarrent pas sur le GPU : reviens à 0 si le serveur ne répond plus."
              value={server.gpu_layers}
              min={-1}
              max={999}
              onChange={(gpu_layers) => setServer({ gpu_layers })}
            />
            <NumberField
              label="Port"
              hint="S'il est pris, le port libre suivant est utilisé."
              value={server.port}
              min={1024}
              max={65_535}
              onChange={(port) => setServer({ port })}
            />
            <NumberField
              label="Threads"
              hint="0 laisse llama.cpp choisir."
              value={server.threads}
              min={0}
              max={256}
              onChange={(threads) => setServer({ threads })}
            />
            <NumberField
              label="Requêtes en parallèle"
              value={server.parallel}
              min={1}
              max={16}
              onChange={(parallel) => setServer({ parallel })}
            />
            <Field label="Cache KV" hint="q8_0 réduit la mémoire utilisée, surtout sur processeur.">
              <Select
                value={server.kv_cache_type}
                options={["f16", "q8_0", "q4_0"].map((id) => ({ id, label: id }))}
                onChange={(kv_cache_type) => setServer({ kv_cache_type })}
              />
            </Field>
            <NumberField
              label="Délai de démarrage"
              hint="En secondes, avant d'abandonner le chargement."
              value={server.startup_timeout_secs}
              min={10}
              max={3600}
              onChange={(startup_timeout_secs) => setServer({ startup_timeout_secs })}
            />
            <LinesField
              label="Arguments supplémentaires"
              hint="Passés tels quels à llama-server, un par ligne."
              value={server.extra_args}
              onChange={(extra_args) => setServer({ extra_args })}
            />
            <Toggle
              checked={server.flash_attn}
              onChange={(flash_attn) => setServer({ flash_attn })}
              label="Flash attention"
              description="Option -fa. Plus rapide sur la plupart des machines."
            />
            <Toggle
              checked={server.no_repack}
              onChange={(no_repack) => setServer({ no_repack })}
              label="Désactiver le repack"
              description="Option -nr. Conseillé sur processeur x86."
            />
            <Toggle
              checked={server.lazy_mode}
              onChange={(lazy_mode) => setServer({ lazy_mode })}
              label="Mode faible mémoire"
              description="Option --lazy-mode. Laisse une partie du model sur le disque : moins de mémoire, réponses plus lentes."
            />
          </>
        )}
      </Section>
    </>
  );
}
