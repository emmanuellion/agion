import { useEffect, useState } from "react";
import { api, errorMessage } from "../../lib/api";
import { told } from "../../lib/i18n";
import { Section, Toggle, type TabProps } from "./fields";

type Status = Awaited<ReturnType<typeof api.phoneStatus>>;

/** Following the conversations from a phone on the same network. */
export function Phone({ draft, update }: Pick<TabProps, "draft" | "update">) {
  const { enabled, token } = draft.phone;
  const [status, setStatus] = useState<Status>(null);
  const [error, setError] = useState<string | null>(null);

  // It opens once the settings are saved, which this tab is not told.
  useEffect(() => {
    if (!enabled) return;
    let current = true;
    const look = () =>
      api.phoneStatus().then(
        (next) => {
          if (!current) return;
          setStatus(next);
          setError(null);
        },
        (cause) => current && setError(errorMessage(cause)),
      );
    void look();
    const timer = setInterval(look, 2000);
    return () => {
      current = false;
      clearInterval(timer);
    };
  }, [enabled]);

  const problem = error ?? (status?.error ? told(status.error) : null);
  const set = (phone: Partial<typeof draft.phone>) =>
    update((config) => ({ ...config, phone: { ...config.phone, ...phone } }));

  return (
    <Section
      title="Téléphone"
      description="Suivre l'agent, lui répondre et valider ses actions depuis le navigateur d'un téléphone connecté au même réseau."
    >
      <Toggle
        checked={enabled}
        onChange={(on) => set({ enabled: on })}
        label="Suivre l'agent depuis mon téléphone"
        description="Le lien donne accès à tes conversations et n'est pas chiffré : active-le chez toi, pas sur un Wi-Fi public. Windows peut demander une fois d'autoriser Agion sur le réseau."
      />
      {enabled && problem && <p className="form-error">{problem}</p>}
      {enabled && !problem && (!status || !token) && (
        <p className="hint">Enregistre les réglages pour obtenir le QR code.</p>
      )}
      {enabled && !problem && status && token && (
        <div className="phone">
          <svg
            className="phone__code"
            viewBox={`-4 -4 ${status.qr.length + 8} ${status.qr.length + 8}`}
            role="img"
            aria-label="QR code à scanner avec le téléphone"
            shapeRendering="crispEdges"
          >
            <path
              d={status.qr
                .flatMap((row, y) =>
                  [...row].map((cell, x) => (cell === "1" ? `M${x} ${y}h1v1h-1z` : "")),
                )
                .join("")}
            />
          </svg>
          <div className="phone__text">
            <p className="hint">Scanne ce code avec l'appareil photo, ou ouvre cette adresse :</p>
            <code>{status.url}</code>
            <button
              type="button"
              className="button button--small"
              onClick={() => set({ token: "" })}
            >
              Changer le lien
            </button>
            <p className="hint">
              L'ancien lien cesse de marcher une fois les réglages enregistrés.
            </p>
          </div>
        </div>
      )}
    </Section>
  );
}
