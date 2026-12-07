import { useEffect, useRef, useState } from "react";
import type { ApiCredit, ApiProfile, ModelPrice, UsageSummary } from "../../lib/types";
import { api, errorMessage } from "../../lib/api";
import { formatNumber } from "../../lib/format";
import {
  DEFAULT_ALERT,
  formatMoney,
  formatTokens,
  isLow,
  periodTotals,
  remaining,
  type Period,
  type Remaining,
} from "../../lib/usage";
import { Section } from "./fields";

const CURRENCIES = ["USD", "EUR", "GBP", "CNY"];
const PERIODS: Array<[Period, string]> = [
  ["today", "Aujourd'hui"],
  ["month", "30 derniers jours"],
  ["total", "Depuis le début"],
];
const moment = new Intl.DateTimeFormat("fr-FR", {
  day: "numeric",
  month: "short",
  hour: "2-digit",
  minute: "2-digit",
});
const hour = new Intl.DateTimeFormat("fr-FR", { hour: "2-digit", minute: "2-digit" });
const NO_USAGE: UsageSummary = { models: [], reference: null };
const STATEMENT_HINT =
  "Agion retient l'instant du relevé et en déduit ce qui est consommé ensuite.";

/** « 12,5 », « 12.5 » or « 1 000,50 » to a number; null for anything else, or below zero. */
function amountOf(text: string): number | null {
  const digits = text.replace(/\s/g, "").replace(",", ".");
  const value = Number(digits);
  return digits !== "" && Number.isFinite(value) && value >= 0 ? value : null;
}

/** Reads what a connection consumed and what its service says is left, once per connection. */
function useUsage(profile: ApiProfile) {
  const [summary, setSummary] = useState<UsageSummary | null>(null);
  const [credit, setCredit] = useState<ApiCredit | null>(null);
  const [readAt, setReadAt] = useState<number | null>(null);
  const [creditError, setCreditError] = useState<string | null>(null);
  const [asking, setAsking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const alive = useRef(true);

  const askService = async () => {
    if (!profile.base_url.trim()) return;
    setAsking(true);
    setCreditError(null);
    try {
      const fresh = await api.fetchApiCredit(profile.base_url, profile.api_key);
      if (!alive.current) return;
      setCredit(fresh);
      setReadAt(fresh ? Date.now() : null);
    } catch (cause) {
      if (!alive.current) return;
      setCredit(null);
      setCreditError(errorMessage(cause));
    }
    setAsking(false);
  };

  const refresh = () => {
    api
      .getApiUsage(profile.id)
      .then((fresh) => alive.current && setSummary(fresh))
      .catch((cause) => alive.current && setError(errorMessage(cause)));
    void askService();
  };

  // Once per connection: typing a key above must not call the service at each letter.
  useEffect(() => {
    alive.current = true;
    refresh();
    return () => {
      alive.current = false;
    };
  }, [profile.id]);

  /** Saves a record and shows the usage it gives back. False when the save failed. */
  const change = async (request: Promise<UsageSummary>) => {
    setError(null);
    try {
      setSummary(await request);
      return true;
    } catch (cause) {
      setError(errorMessage(cause));
      return false;
    }
  };

  return { summary, credit, readAt, creditError, asking, error, refresh, change };
}

/**
 * What an API connection consumed through Agion, and what is left on its
 * account. Changes save at once: they are records, not part of the settings draft.
 */
export function UsageSection({ profile, expert }: { profile: ApiProfile; expert: boolean }) {
  const { summary, credit, readAt, creditError, asking, error, refresh, change } =
    useUsage(profile);
  const [currency, setCurrency] = useState("USD");

  const usage = summary ?? NO_USAGE;
  const left = remaining(usage, credit);
  const reference = usage.reference;
  // Prices are in the currency of the credit: the one known, else the one being typed.
  const money = left.kind === "unknown" ? currency : left.currency;
  // Prices only matter when they do the sum: no balance and no spending from the service.
  const pricesCount = left.kind === "unknown" || (left.kind === "estimate" && !left.exact);

  return (
    <Section
      title="Consommation et crédit"
      description="Ce que cette connexion a consommé depuis Agion, et ce qu'il reste sur le compte. Le comptage commence avec cette version ; une réponse interrompue n'est pas comptée."
    >
      <div className="credit">
        <div className="credit__main">
          <span className="credit__label">Crédit restant</span>
          <strong className={amountClass(left, usage.alert_below)}>{amountText(left)}</strong>
          <span className="hint">
            {sourceText(left, credit, reference, readAt, creditError !== null)}
          </span>
          {creditError && <span className="form-error">Lecture du crédit : {creditError}</span>}
        </div>
        <button type="button" className="button" onClick={refresh} disabled={asking}>
          {asking ? "Lecture" : "Actualiser"}
        </button>
      </div>

      {left.kind !== "service" && (
        <StatementForm
          known={reference !== null}
          currency={currency}
          onCurrency={setCurrency}
          onSave={(amount) =>
            change(api.setCreditReference(profile.id, amount, currency, credit?.spent ?? null))
          }
          onForget={() => void change(api.clearCreditReference(profile.id))}
        />
      )}

      {left.kind !== "unknown" && (
        <AlertForm
          // Starts again from the saved threshold once it is loaded.
          key={String(summary !== null)}
          currency={left.currency}
          threshold={usage.alert_below ?? null}
          onSave={(amount) => change(api.setCreditAlert(profile.id, amount))}
        />
      )}

      <UsageTable usage={usage} currency={money} />

      {profile.model && (pricesCount || expert) && (
        <PriceForm
          // Starts again from the saved price when the model changes or once it is loaded;
          // not after a save, which would wipe its own confirmation.
          key={`${profile.model}:${summary !== null}`}
          model={profile.model}
          currency={money}
          price={priceOf(usage, profile.model)}
          needed={pricesCount}
          onSave={(price) => change(api.setModelPrice(profile.id, profile.model, price, money))}
        />
      )}
      {error && <p className="form-error">{error}</p>}
    </Section>
  );
}

/** The amount read on the service's site, from which what is consumed next is deducted. */
function StatementForm({
  known,
  currency,
  onCurrency,
  onSave,
  onForget,
}: {
  /** A statement is already on record. */
  known: boolean;
  currency: string;
  onCurrency: (code: string) => void;
  onSave: (amount: number) => Promise<boolean>;
  onForget: () => void;
}) {
  const [amount, setAmount] = useState("");
  const typed = amountOf(amount);
  return (
    <div className="field">
      <span className="field__label">
        {known ? "Nouveau relevé" : "Montant restant, lu sur le site du service"}
      </span>
      <div className="field-row statement">
        <input
          value={amount}
          inputMode="decimal"
          placeholder="10,00"
          aria-label="Montant restant"
          onChange={(event) => setAmount(event.target.value)}
        />
        <select
          value={currency}
          aria-label="Devise"
          onChange={(event) => onCurrency(event.target.value)}
        >
          {CURRENCIES.map((code) => (
            <option key={code}>{code}</option>
          ))}
        </select>
        <button
          type="button"
          className="button"
          disabled={typed === null}
          onClick={async () => {
            if (typed !== null && (await onSave(typed))) setAmount("");
          }}
        >
          Enregistrer le relevé
        </button>
        {known && (
          <button type="button" className="button button--quiet-danger" onClick={onForget}>
            Oublier
          </button>
        )}
      </div>
      <span className="hint">{STATEMENT_HINT}</span>
    </div>
  );
}

/** Requests and tokens by period, with their cost once a price is known. */
function UsageTable({ usage, currency }: { usage: UsageSummary; currency: string }) {
  const periods: Array<[Period, string]> = usage.reference
    ? [...PERIODS, ["since_reference", "Depuis le relevé"]]
    : PERIODS;
  const rows = periods.map(([period, label]) => ({ label, ...periodTotals(usage, period) }));
  // Without a price anywhere, a column of dashes says nothing.
  const priced = rows.some((row) => row.cost !== null);
  return (
    <table className="usage">
      <thead>
        <tr>
          <th scope="col">Période</th>
          <th scope="col">Requêtes</th>
          <th scope="col">Entrée</th>
          <th scope="col">dont cache</th>
          <th scope="col">Sortie</th>
          {priced && <th scope="col">Coût</th>}
        </tr>
      </thead>
      <tbody>
        {rows.map(({ label, counters, cost }) => (
          <tr key={label}>
            <th scope="row">{label}</th>
            <td>{formatNumber(counters.requests)}</td>
            <td>{formatTokens(counters.input + counters.cached)}</td>
            <td>{formatTokens(counters.cached)}</td>
            <td>{formatTokens(counters.output)}</td>
            {priced && <td>{cost === null ? "—" : formatMoney(cost, currency)}</td>}
          </tr>
        ))}
      </tbody>
    </table>
  );
}

function priceOf(usage: UsageSummary, model: string): ModelPrice | null {
  return usage.models.find((item) => item.model === model)?.price ?? null;
}

function amountClass(left: Remaining, alertBelow: number | null | undefined): string {
  return isLow(left, alertBelow) ? "credit__amount is-out" : "credit__amount";
}

function amountText(left: Remaining): string {
  if (left.kind === "unknown") return "Inconnu";
  const text = formatMoney(left.amount, left.currency);
  // An estimate from prices is only as good as the prices.
  return left.kind === "estimate" && !left.exact ? `Environ ${text}` : text;
}

function sourceText(
  left: Remaining,
  credit: ApiCredit | null,
  reference: UsageSummary["reference"],
  readAt: number | null,
  /** The service has an address for its credit, but did not answer this time. */
  failed: boolean,
): string {
  const read = readAt ? ` à ${hour.format(readAt)}` : "";
  if (left.kind === "service") {
    // A service that also tells the spending gives the rest under the key's own cap.
    return credit?.spent != null
      ? `Reste sous le plafond de cette clé, lu chez ${credit.source}${read}.`
      : `Lu chez ${credit?.source}${read}.`;
  }
  if (left.kind === "unknown") {
    if (failed) return "En attendant, tu peux saisir le montant affiché sur le site du service.";
    return credit
      ? `${credit.source} indique la dépense de la clé, pas le solde du compte. Saisis le montant affiché sur son site.`
      : "Ce service n'indique pas le crédit. Saisis le montant affiché sur son site.";
  }
  const base = `${formatMoney(reference?.amount ?? 0, left.currency)} relevés le ${moment.format(reference?.at ?? 0)}`;
  if (left.exact) {
    return `${base}, moins ${formatMoney(left.spent, left.currency)} dépensés depuis selon ${credit?.source}.`;
  }
  const missing = left.unpriced.length
    ? ` Prix manquant pour ${left.unpriced.join(", ")} : sa consommation n'est pas déduite.`
    : "";
  return `${base}, moins ${formatMoney(left.spent, left.currency)} consommés depuis, aux prix renseignés.${missing}`;
}

/** Credit under which the sidebar turns red and a message warns. Empty: the default. */
function AlertForm({
  currency,
  threshold,
  onSave,
}: {
  currency: string;
  threshold: number | null;
  onSave: (amount: number | null) => Promise<boolean>;
}) {
  const [text, setText] = useState(threshold === null ? "" : String(threshold));
  const [saved, setSaved] = useState(false);
  const value = amountOf(text);
  const valid = text.trim() === "" || value !== null;
  return (
    <div className="field">
      <label className="field__label" htmlFor="credit-alert">
        Me prévenir quand il reste moins de
      </label>
      <div className="field-row statement">
        <input
          id="credit-alert"
          value={text}
          inputMode="decimal"
          placeholder={DEFAULT_ALERT.toFixed(2).replace(".", ",")}
          onChange={(event) => {
            setText(event.target.value);
            setSaved(false);
          }}
        />
        <span className="statement__unit">{currency}</span>
        <button
          type="button"
          className="button"
          disabled={!valid}
          onClick={async () => setSaved(await onSave(text.trim() === "" ? null : value))}
        >
          Enregistrer le seuil
        </button>
      </div>
      <span className="hint" role="status">
        {saved
          ? "Seuil enregistré."
          : "Sous ce montant, le crédit passe en rouge dans la barre latérale et un message te prévient."}
      </span>
    </div>
  );
}

/** Price of the connection's model. Saving three empty fields forgets it. */
function PriceForm({
  model,
  currency,
  price,
  needed,
  onSave,
}: {
  model: string;
  currency: string;
  price: ModelPrice | null;
  /** The remaining credit is computed from these prices. */
  needed: boolean;
  onSave: (price: ModelPrice | null) => Promise<boolean>;
}) {
  const text = (value: number | null | undefined) => (value == null ? "" : String(value));
  const [input, setInput] = useState(text(price?.input));
  const [cached, setCached] = useState(text(price?.cached));
  const [output, setOutput] = useState(text(price?.output));
  const [saved, setSaved] = useState(false);
  const empty = !input.trim() && !cached.trim() && !output.trim();
  const values = { input: amountOf(input), cached: amountOf(cached), output: amountOf(output) };
  const valid =
    empty ||
    (values.input !== null && values.output !== null && (!cached.trim() || values.cached !== null));
  const fields: Array<[string, string, (value: string) => void, string]> = [
    ["Entrée", input, setInput, "0,00"],
    ["Entrée en cache", cached, setCached, "comme l'entrée"],
    ["Sortie", output, setOutput, "0,00"],
  ];

  return (
    <div className="field">
      <span className="field__label">
        Prix de {model}, par million de tokens ({currency})
      </span>
      <div className="prices">
        {fields.map(([label, value, set, placeholder]) => (
          <label className="field" key={label}>
            <span className="hint">{label}</span>
            <input
              value={value}
              inputMode="decimal"
              placeholder={placeholder}
              onChange={(event) => {
                set(event.target.value);
                setSaved(false);
              }}
            />
          </label>
        ))}
        <button
          type="button"
          className="button"
          disabled={!valid}
          onClick={async () => {
            const next = empty
              ? null
              : { input: values.input ?? 0, cached: values.cached, output: values.output ?? 0 };
            setSaved(await onSave(next));
          }}
        >
          Enregistrer les prix
        </button>
      </div>
      <span className="hint" role="status">
        {saved
          ? "Prix enregistrés."
          : needed
            ? "Ils servent à déduire la consommation du relevé. Copie-les depuis la page des tarifs du service."
            : "Ils servent à chiffrer la consommation. Copie-les depuis la page des tarifs du service."}
      </span>
    </div>
  );
}
