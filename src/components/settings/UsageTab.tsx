import { useEffect, useMemo, useState, type KeyboardEvent } from "react";
import { api, errorMessage } from "../../lib/api";
import { language } from "../../lib/i18n";
import type { SettingsTab, UsageReport } from "../../lib/types";
import { formatMoney, formatTokens } from "../../lib/usage";
import {
  LOCAL,
  axisTop,
  cachedShare,
  fresh,
  summarise,
  tokens,
  warmGain,
  type Group,
  type Money,
  type Total,
} from "../../lib/usageReport";
import { Fold, Section, Segmented, type TabProps } from "./fields";

type Days = "7" | "30" | "90";

const sum = (money: Money) =>
  [...money].map(([currency, amount]) => formatMoney(amount, currency)).join(" + ");
const percent = (share: number) => `${Math.round(share * 100)} %`;

/** The cost of a line of a table: « + » when a part of it has no price. */
function costOf({ cost, unpriced }: Total): string {
  if (cost.size) return sum(cost) + (unpriced ? " +" : "");
  return unpriced ? "Sans prix" : "Gratuit";
}

export function UsageTab({
  draft,
  onOpenSettings,
}: Pick<TabProps, "draft"> & { onOpenSettings: (tab: SettingsTab) => void }) {
  const [report, setReport] = useState<UsageReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [count, setCount] = useState<Days>("30");

  useEffect(() => {
    let left = false;
    api.getUsageReport().then(
      (found) => !left && setReport(found),
      (cause) => !left && setError(errorMessage(cause)),
    );
    return () => {
      left = true;
    };
  }, []);

  const found = useMemo(() => report && summarise(report, Number(count)), [report, count]);
  const connection = (id: string) =>
    id === LOCAL
      ? "Model local"
      : (draft.model.profiles.find((profile) => profile.id === id)?.name ?? "Connexion supprimée");

  if (error) {
    return (
      <p className="form-error" role="alert">
        {error}
      </p>
    );
  }
  const loading = (
    <p className="hint" role="status">
      Calcul en cours…
    </p>
  );
  return (
    <>
      <Section title="Consommation par jour">
        <Segmented
          label="Période"
          value={count}
          options={[
            { id: "7", label: "7 jours" },
            { id: "30", label: "30 jours" },
            { id: "90", label: "90 jours" },
          ]}
          onChange={setCount}
        />
        {found ? <Consumed found={found} onOpenSettings={onOpenSettings} /> : loading}
      </Section>

      {found && tokens(found.whole.used) > 0 && (
        <>
          <Section title="Par projet">
            <Table
              first="Projet"
              rows={found.projects.map((group) => ({
                ...group,
                name:
                  group.project === "" ? "Discussions libres" : (group.project ?? "Projet inconnu"),
              }))}
            />
            {found.projects.some((group) => group.project === null) && (
              <p className="hint">
                « Projet inconnu » : surtout les appels faits avant l'arrivée de ce bilan.
              </p>
            )}
          </Section>
          <Section title="Par model">
            <Table
              first="Model"
              rows={found.models.map((group) => ({
                ...group,
                name: group.model,
                about: connection(group.profile),
              }))}
            />
            <p className="hint">
              Le coût suit les prix que tu as renseignés. Avec un abonnement, c'est ce que tu aurais
              payé à l'usage, pas une facture.
            </p>
          </Section>
        </>
      )}

      <Section
        title="Flamme"
        description="Elle fait relire une conversation pendant tes pauses, pour qu'elle reste dans le cache. Relire coûte environ dix fois moins que tout renvoyer."
      >
        {found ? <Flame warm={found.warm} /> : loading}
      </Section>
    </>
  );
}

type Found = ReturnType<typeof summarise>;

function Consumed({
  found: { whole, days },
  onOpenSettings,
}: {
  found: Found;
  onOpenSettings: (tab: SettingsTab) => void;
}) {
  if (tokens(whole.used) === 0)
    return <p className="hint">Rien n'a été consommé sur cette période.</p>;
  return (
    <>
      <dl className="report-tiles">
        <Tile name="Tokens" value={formatTokens(tokens(whole.used))} />
        <Tile name="Coût" value={costOf(whole)} />
        <Tile name="Relu depuis le cache" value={percent(cachedShare(whole.used))} />
        <Tile
          name="Économisé par le cache"
          value={
            whole.saved.size ? sum(whole.saved) : `${formatTokens(whole.used.cached)} tokens relus`
          }
        />
      </dl>
      {whole.unpriced && (
        <p className="hint">
          Des models n'ont pas de prix : leur coût n'est pas compté.{" "}
          <button type="button" className="link" onClick={() => onOpenSettings("providers")}>
            Renseigner les prix
          </button>
        </p>
      )}
      <Chart days={days} />
      <div className="folds">
        <Fold title="Détail par jour" count="">
          <Table
            first="Jour"
            rows={days
              .filter((day) => tokens(day.used) > 0)
              .reverse()
              .map((day) => ({ ...day, name: dayName(day.key) }))}
          />
        </Fold>
      </div>
    </>
  );
}

function Flame({ warm }: { warm: Found["warm"] }) {
  if (warm.pings === 0) return <p className="hint">Elle n'a pas servi sur cette période.</p>;
  return (
    <>
      <p className="report-verdict">
        {warmGain(warm) > 0
          ? "Elle vaut le coup : elle a évité plus qu'elle n'a coûté."
          : "Pour l'instant, elle coûte plus qu'elle n'évite."}
      </p>
      <dl className="report-tiles">
        <Tile name="Relectures" value={String(warm.pings)} />
        <Tile name="Tokens relus" value={formatTokens(warm.read)} />
        <Tile name="Reprises sauvées" value={String(warm.resumed)} />
        <Tile name="Tokens non renvoyés" value={formatTokens(warm.saved)} />
      </dl>
    </>
  );
}

function Tile({ name, value }: { name: string; value: string }) {
  return (
    <div>
      <dt>{name}</dt>
      <dd>{value}</dd>
    </div>
  );
}

const DAY = new Intl.DateTimeFormat(language === "en" ? "en-GB" : "fr-FR", {
  day: "numeric",
  month: "short",
  timeZone: "UTC",
});
const dayName = (day: string) => DAY.format(new Date(`${day}T00:00:00Z`));

/** One column per day. The pointer, or the arrows of the keyboard, reads each one. */
function Chart({ days }: { days: Group[] }) {
  const [picked, setPicked] = useState<number | null>(null);
  const top = axisTop(Math.max(...days.map((day) => tokens(day.used))));
  const last = days.length - 1;
  const shown = picked === null ? undefined : days[picked];

  const move = (event: KeyboardEvent) => {
    const from = picked ?? last;
    const to = { ArrowLeft: from - 1, ArrowRight: from + 1, Home: 0, End: last }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    setPicked(Math.min(last, Math.max(0, to)));
  };

  return (
    <figure className="report-chart">
      <figcaption>
        <span className="is-fresh">Nouveaux tokens</span>
        <span className="is-cached">Relus depuis le cache</span>
      </figcaption>
      <div
        className="report-chart__plot"
        role="group"
        tabIndex={0}
        aria-label="Tokens par jour. Les flèches passent d'un jour à l'autre."
        onKeyDown={move}
        onFocus={(event) => event.currentTarget.matches(":focus-visible") && setPicked(last)}
        onBlur={() => setPicked(null)}
        onPointerLeave={() => setPicked(null)}
      >
        {[1, 0.5, 0].map((part) => (
          <span key={part} className="report-chart__line" style={{ bottom: `${part * 100}%` }}>
            {formatTokens(top * part)}
          </span>
        ))}
        <div className="report-chart__days">
          {days.map((day, index) => (
            <div
              key={day.key}
              className={index === picked ? "is-picked" : undefined}
              onPointerEnter={() => setPicked(index)}
            >
              {day.used.cached > 0 && (
                <i className="is-cached" style={{ height: `${(day.used.cached / top) * 100}%` }} />
              )}
              {fresh(day.used) > 0 && (
                <i className="is-fresh" style={{ height: `${(fresh(day.used) / top) * 100}%` }} />
              )}
            </div>
          ))}
        </div>
        {shown && (
          <div
            className="report-chart__tip"
            role="status"
            style={
              picked! > last / 2
                ? { right: `${((last - picked! + 1) / days.length) * 100}%` }
                : { left: `${((picked! + 1) / days.length) * 100}%` }
            }
          >
            <strong>{dayName(shown.key)}</strong>
            <span>{formatTokens(tokens(shown.used))} tokens</span>
            {tokens(shown.used) > 0 && (
              <>
                <span>{formatTokens(fresh(shown.used))} nouveaux</span>
                <span>{formatTokens(shown.used.cached)} du cache</span>
                <span>{costOf(shown)}</span>
              </>
            )}
          </div>
        )}
      </div>
      <div className="report-chart__axis" aria-hidden>
        <span>{dayName(days[0].key)}</span>
        <span>{dayName(days[last].key)}</span>
      </div>
    </figure>
  );
}

function Table({
  first,
  rows,
}: {
  first: string;
  rows: Array<Group & { name: string; about?: string }>;
}) {
  return (
    <div className="report-table">
      <table className="usage">
        <thead>
          <tr>
            <th scope="col">{first}</th>
            <th scope="col">Nouveaux</th>
            <th scope="col">Du cache</th>
            <th scope="col">Coût</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.key}>
              <th scope="row">
                {row.name}
                {row.about && <span>{row.about}</span>}
              </th>
              <td>{formatTokens(fresh(row.used))}</td>
              <td>{formatTokens(row.used.cached)}</td>
              <td>{costOf(row)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
