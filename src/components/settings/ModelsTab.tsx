import { useState } from "react";
import { ChevronLeft, ChevronRight, Plus, Trash2 } from "lucide-react";
import type { ApiProfile, ModelCandidate } from "../../lib/types";
import { programOf, programUrl } from "../../lib/models";
import { cn, modelDisplayName } from "../../lib/format";
import { Section, type TabProps } from "./fields";
import { AgentForm, AgentsOffer, accountName } from "./LocalAgents";
import { UsageSection } from "./UsageSection";
import { BLANK, BLANK_PROVIDER, host } from "../../lib/services";
import { ApiProfileForm } from "./ApiProfileForm";
import { LocalModel } from "./LocalModel";

interface Props extends TabProps {
  /** Lists the providers, each with the models of many makers, instead of the single models. */
  providers?: boolean;
  models: ModelCandidate[];
  onRefreshModels: (everywhere?: boolean) => Promise<void>;
  onOpenServer: () => void;
}

/** Id of the local llama.cpp entry in the list; API profiles use their own id. */
const LOCAL = "local";

/** A line of the two lists of connections. */
interface Row {
  id: string;
  name: string;
  meta: string;
  incomplete: boolean;
  /** Null for the local model. */
  profile: ApiProfile | null;
}

export function ModelsTab({
  providers = false,
  draft,
  update,
  expert,
  models,
  onRefreshModels,
  onOpenServer,
}: Props) {
  const { provider, profiles, active_profile } = draft.model;
  const activeId = provider === "api" ? active_profile : LOCAL;
  /** The connection whose page is open; null shows the list. */
  const [openId, setOpenId] = useState<string | null>(null);
  const [removed, setRemoved] = useState<{
    profile: ApiProfile;
    index: number;
    wasActive: boolean;
  } | null>(null);
  const current = profiles.find((item) => item.id === openId) ?? null;
  const program = programOf(current?.base_url);

  const setModel = (patch: Partial<typeof draft.model>) =>
    update((config) => ({ ...config, model: { ...config.model, ...patch } }));

  const add = (blank: ApiProfile) => {
    const id = `api-${Date.now().toString(36)}`;
    // Becomes the model in use only when nothing usable is selected yet.
    const nothingUsable = provider === "local" && !draft.model_path;
    setModel({
      profiles: [...profiles, { ...blank, id }],
      ...(nothingUsable ? { provider: "api" as const, active_profile: id } : {}),
    });
    setOpenId(id);
    setRemoved(null);
  };

  const remove = (profile: ApiProfile) => {
    const index = profiles.findIndex((item) => item.id === profile.id);
    const rest = profiles.filter((item) => item.id !== profile.id);
    const wasActive = activeId === profile.id;
    if (wasActive) {
      setModel({
        profiles: rest,
        active_profile: rest[0]?.id ?? "",
        provider: rest.length > 0 ? "api" : "local",
      });
    } else {
      setModel({ profiles: rest });
    }
    setRemoved({ profile, index, wasActive });
  };

  const restore = () => {
    if (!removed) return;
    const { profile, index, wasActive } = removed;
    update((config) => {
      const list = [...config.model.profiles];
      list.splice(Math.min(index, list.length), 0, profile);
      return {
        ...config,
        model: {
          ...config.model,
          profiles: list,
          ...(wasActive ? { provider: "api" as const, active_profile: profile.id } : {}),
        },
      };
    });
    setRemoved(null);
  };

  // Needs an API to answer instead: the app cannot run with no connection.
  const removeLocal = () => {
    const next = profiles.find((item) => item.id === active_profile) ?? profiles[0];
    update((config) => ({
      ...config,
      model_path: null,
      model: { ...config.model, provider: "api", active_profile: next.id },
    }));
    setRemoved(null);
  };

  // Without a file the local entry goes away, unless it is the only one.
  const localListed = Boolean(draft.model_path) || profiles.length === 0;
  const rows: Row[] = [
    ...(localListed
      ? [
          {
            id: LOCAL,
            name: draft.model_path ? modelDisplayName(draft.model_path) : "Model local",
            meta: draft.model_path ? "Sur cet ordinateur, avec llama.cpp" : "Aucun fichier choisi",
            incomplete: !draft.model_path,
            profile: null,
          },
        ]
      : []),
    ...profiles.map((profile) => ({
      id: profile.id,
      name: profile.name || "Sans nom",
      meta: [
        profile.model || "Model à choisir",
        programOf(profile.base_url)
          ? profile.config_dir || "avec le programme de cet ordinateur"
          : profile.base_url && host(profile.base_url),
      ]
        .filter(Boolean)
        .join(", "),
      incomplete: !profile.model || !profile.base_url,
      profile,
    })),
  ];

  const item = (row: Row) => (
    <li key={row.id} className="connection">
      <button
        type="button"
        className="connection__main"
        // The search of the settings opens a connection by its kind.
        data-connection={row.profile ? "api" : "local"}
        onClick={() => setOpenId(row.id)}
        aria-current={row.id === activeId}
      >
        <span className="connection__name">{row.name}</span>
        <span className={cn("connection__meta", row.incomplete && "is-incomplete")}>
          {row.meta}
        </span>
      </button>
      {row.id === activeId && !row.incomplete && <span className="connection__used">Utilisée</span>}
      {row.profile || (draft.model_path && profiles.length > 0) ? (
        <button
          type="button"
          className="icon-button connection__remove"
          aria-label={`Supprimer ${row.name}`}
          title="Supprimer"
          onClick={() => (row.profile ? remove(row.profile) : removeLocal())}
        >
          <Trash2 size={15} aria-hidden />
        </button>
      ) : (
        <span className="connection__remove" aria-hidden />
      )}
      <ChevronRight size={15} className="connection__chevron" aria-hidden />
    </li>
  );
  const undo = removed && (
    <p className="connections__undo" role="status">
      « {removed.profile.name || "Sans nom"} » retiré de la liste.{" "}
      <button type="button" className="link" onClick={restore}>
        Rétablir
      </button>
    </p>
  );

  const change = (id: string, patch: Partial<ApiProfile>) =>
    // From the latest config: a connection test ends after edits made meanwhile.
    update((config) => ({
      ...config,
      model: {
        ...config.model,
        profiles: config.model.profiles.map((item) =>
          item.id === id ? { ...item, ...patch } : item,
        ),
      },
    }));

  if (openId !== null) {
    return (
      <div className="connection-page">
        {/* Takes the focus of the row just opened, which is gone. */}
        <button
          type="button"
          className="ghost connection-page__back"
          autoFocus
          onClick={() => setOpenId(null)}
        >
          <ChevronLeft size={15} aria-hidden />
          {providers ? "Tous les providers" : "Toutes les connexions"}
        </button>
        {current && program ? (
          <AgentForm
            profile={current}
            program={program}
            onChange={(patch) => change(current.id, patch)}
          />
        ) : current ? (
          <>
            <ApiProfileForm
              profile={current}
              draft={draft}
              update={update}
              expert={expert}
              onChange={(patch) => change(current.id, patch)}
            />
            <UsageSection profile={current} expert={expert} />
          </>
        ) : (
          <LocalModel
            draft={draft}
            update={update}
            expert={expert}
            models={models}
            onRefreshModels={onRefreshModels}
            onOpenServer={onOpenServer}
          />
        )}
      </div>
    );
  }

  const list = (
    <Section
      title={providers ? "Comptes" : "Connexions"}
      description={
        providers
          ? "Un seul compte pour les models de plusieurs éditeurs."
          : "Un model sur cet ordinateur, ou l'API d'un éditeur."
      }
    >
      <ul className="connections">
        {rows.filter((row) => Boolean(row.profile?.models) === providers).map(item)}
        <li>
          <button
            type="button"
            className="connection__add"
            onClick={() => add(providers ? BLANK_PROVIDER : BLANK)}
          >
            <Plus size={15} aria-hidden />
            {providers ? "Ajouter un provider" : "Connecter une API"}
          </button>
        </li>
        {!providers && !localListed && (
          <li>
            <button type="button" className="connection__add" onClick={() => setOpenId(LOCAL)}>
              <Plus size={15} aria-hidden />
              Ajouter un model local
            </button>
          </li>
        )}
      </ul>
      {undo}
    </Section>
  );
  return (
    <>
      {list}
      {providers && (
        <AgentsOffer
          connected={profiles}
          onConnect={(program, config_dir, model) =>
            add({
              ...BLANK_PROVIDER,
              name: accountName(program, config_dir),
              base_url: programUrl(program),
              config_dir,
              model,
              context_window: 200_000,
            })
          }
        />
      )}
    </>
  );
}
