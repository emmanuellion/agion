import type { SpendLimit } from "../../lib/types";
import { Section } from "./fields";

const SCOPES: Array<{ id: SpendLimit["scope"]; label: string; hint: string; timed?: boolean }> = [
  { id: "conversation", label: "Une conversation", hint: "Depuis son début, subagents compris" },
  { id: "day", label: "Une journée", hint: "Toutes les conversations et connexions" },
  { id: "subagent", label: "Un subagent", hint: "Pour chaque mission", timed: true },
  {
    id: "goal",
    label: "Un objectif",
    hint: "L'agent qui travaille en boucle avec /goal",
    timed: true,
  },
  { id: "task", label: "Une tâche planifiée", hint: "Pour chaque lancement", timed: true },
];
const UNITS: Array<{ id: SpendLimit["unit"]; label: string; step: number }> = [
  { id: "cost", label: "Argent", step: 0.5 },
  { id: "tokens", label: "Tokens", step: 100_000 },
  { id: "minutes", label: "Minutes", step: 5 },
];

/** Amounts that warn the user or stop the agent, for each kind of work. */
export function SpendLimits({
  limits,
  onChange,
}: {
  limits: SpendLimit[];
  onChange: (limits: SpendLimit[]) => void;
}) {
  const change = (scope: SpendLimit["scope"], patch: Partial<SpendLimit>) => {
    const known = limits.find((limit) => limit.scope === scope);
    const next: SpendLimit = { scope, unit: "cost", alert: 0, stop: 0, ...known, ...patch };
    onChange([...limits.filter((limit) => limit.scope !== scope), next]);
  };

  return (
    <Section
      title="Alertes et arrêts"
      description="Agion te prévient au premier montant, et arrête l'agent au second. Laisse vide pour ne pas en mettre."
    >
      <div className="spend" role="table" aria-label="Alertes et arrêts">
        <div className="spend__row spend__row--head" role="row">
          <span role="columnheader">Pour</span>
          <span role="columnheader">Mesure</span>
          <span role="columnheader">M'alerter à</span>
          <span role="columnheader">Arrêter à</span>
        </div>
        {SCOPES.map((scope) => {
          const limit = limits.find((item) => item.scope === scope.id);
          const unit = UNITS.find((item) => item.id === limit?.unit) ?? UNITS[0];
          const amount = (field: "alert" | "stop", label: string) => (
            <span role="cell">
              <input
                type="number"
                min={0}
                step={unit.step}
                value={limit?.[field] || ""}
                placeholder="Aucun"
                aria-label={`${label}, ${scope.label.toLowerCase()}`}
                onChange={(event) =>
                  change(scope.id, { [field]: Math.max(0, Number(event.target.value)) })
                }
              />
            </span>
          );
          const late = !!limit && limit.stop > 0 && limit.alert >= limit.stop;
          return (
            <div className="spend__row" role="row" key={scope.id}>
              <span role="rowheader">
                {scope.label}
                <span className="hint">
                  {late ? "L'alerte n'arrivera pas avant l'arrêt : baisse-la" : scope.hint}
                </span>
              </span>
              <span role="cell">
                <select
                  value={unit.id}
                  aria-label={`Mesure, ${scope.label.toLowerCase()}`}
                  // An amount of money means nothing in tokens: both start over.
                  onChange={(event) =>
                    change(scope.id, {
                      unit: event.target.value as SpendLimit["unit"],
                      alert: 0,
                      stop: 0,
                    })
                  }
                >
                  {UNITS.filter((item) => item.id !== "minutes" || scope.timed).map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.label}
                    </option>
                  ))}
                </select>
              </span>
              {amount("alert", "M'alerter à")}
              {amount("stop", "Arrêter à")}
            </div>
          );
        })}
      </div>
      <p className="hint">
        L'argent se compte dans la monnaie de chaque connexion, avec les prix que tu as donnés dans
        Models. Un model sans prix, le model local et l'abonnement d'un agent (Claude Code, Codex…)
        n'y comptent pas : prends les tokens, lus et écrits, cache compris. La mesure est faite
        entre deux étapes, donc le total peut dépasser un peu l'arrêt.
      </p>
    </Section>
  );
}
