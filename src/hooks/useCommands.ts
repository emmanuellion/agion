import type { Config, ModelCandidate, Session } from "../lib/types";
import { EFFORTS, effortsOf } from "../lib/efforts";
import { activeModelName, formatNumber } from "../lib/format";
import {
  choiceLabel,
  fullLabel,
  matches,
  modelGroups,
  sessionModel,
  type ModelChoice,
} from "../lib/models";
import type { useApiModels } from "./useApiModels";
import type { useSessions } from "./useSessions";

interface Options {
  config: Config | null;
  run: ReturnType<typeof useSessions>["run"];
  toast: (kind: "error" | "info" | "success", text: string) => void;
  models: ModelCandidate[];
  apiModels: ReturnType<typeof useApiModels>;
  settingsOf: (config: Config, own: Session["choice"]) => Config;
  selectModel: (id: string, choice: ModelChoice) => Promise<boolean>;
  keepModel: (id: string, next: Config) => Promise<boolean>;
  showHelp: () => void;
  /** Shows the usage in the conversation itself. */
  showUsage: (id: string) => void;
  /** Opens the form that gives a request to several models. */
  compare: (id: string, prompt: string) => void;
}

/** The slash commands that act on a conversation without sending a message. */
export function useCommands({
  config,
  run,
  toast,
  models,
  apiModels,
  settingsOf,
  selectModel,
  keepModel,
  showHelp,
  showUsage,
  compare,
}: Options) {
  /** Shortens the conversation now, for the model it uses. */
  const compactNow = async (id: string, focus: string) => {
    if (!config) return;
    const { session, running } = run.view(id);
    if (running) {
      toast("error", "Une réponse est en cours : attends la fin pour compacter.");
      return;
    }
    const own = settingsOf(config, session?.choice);
    const done = await run.view(id).compact(own.model, focus || undefined);
    if (!done) return;
    toast(
      "success",
      done.summarized_messages > 0
        ? `Conversation compactée : environ ${formatNumber(done.before)} tokens ramenés à ${formatNumber(done.after)}.`
        : "Conversation déjà courte, gardée telle quelle.",
    );
  };

  /** Changes the model of one conversation, by name. */
  const switchModel = async (id: string, query: string) => {
    if (!config) return;
    const own = settingsOf(config, run.view(id).session?.choice);
    const needle = query.trim().toLowerCase();
    const all = modelGroups(own, apiModels, models).flatMap((group) => group.models);
    if (!needle) {
      const { profile, model } = sessionModel(own);
      const used = all.find((item) => item.profile === profile && item.model === model);
      toast(
        "info",
        `Model de cette conversation : ${used ? fullLabel(used) : activeModelName(own)}.`,
      );
      return;
    }
    const choice =
      all.find(
        (item) => choiceLabel(item).toLowerCase() === needle || item.model.toLowerCase() === needle,
      ) ?? all.find((item) => matches(needle, choiceLabel(item), item.model, item.origin));
    if (!choice) {
      toast("error", `Aucun model ne correspond à « ${query} ».`);
      return;
    }
    if (await selectModel(id, choice)) {
      toast("success", `Model de cette conversation : ${fullLabel(choice)}.`);
    }
  };

  /** Changes the effort of one conversation, by name or by its first letters. */
  const switchEffort = async (id: string, query: string) => {
    if (!config) return;
    const own = settingsOf(config, run.view(id).session?.choice);
    const levels = effortsOf(own, apiModels);
    const current = own.agent.reasoning_effort;
    const label = (level: string) => EFFORTS.find((item) => item.id === level)?.label ?? level;
    const needle = query.trim().toLowerCase();
    if (!needle) {
      toast("info", `Effort : ${label(current)}. Niveaux : ${levels.join(", ")}.`);
      return;
    }
    const found =
      EFFORTS.find((item) => item.id === needle || item.label.toLowerCase() === needle)?.id ??
      levels.find((level) => level.startsWith(needle));
    if (!found || !levels.includes(found)) {
      toast(
        "error",
        `Niveau inconnu pour ce model : « ${query} ». Disponibles : ${levels.join(", ")}.`,
      );
      return;
    }
    if (await keepModel(id, { ...own, agent: { ...own.agent, reasoning_effort: found } })) {
      toast("success", `Effort : ${label(found)}.`);
    }
  };

  /** A slash command that acts on the conversation without sending a message. True when it did. */
  const runCommand = (id: string, text: string): boolean => {
    const [word, ...rest] = text.split(/\s+/);
    const command = word.toLowerCase();
    const arg = rest.join(" ").trim();
    if (command === "/help") {
      showHelp();
      return true;
    }
    if (command === "/usage" || command === "/stats") {
      showUsage(id);
      return true;
    }
    if (command === "/compare") {
      compare(id, text.slice(word.length).trim());
      return true;
    }
    if (command === "/compact") {
      void compactNow(id, arg);
      return true;
    }
    if (command === "/model") {
      void switchModel(id, arg);
      return true;
    }
    if (command === "/effort") {
      void switchEffort(id, arg);
      return true;
    }
    if (command === "/goal" && !arg) {
      const goal = run.view(id).session?.goal;
      toast(
        "info",
        goal
          ? `Objectif : ${goal}`
          : "Aucun objectif défini. Écris /goal <objectif> pour en fixer un.",
      );
      return true;
    }
    return false;
  };

  return runCommand;
}
