import { useEffect, useRef, useState } from "react";
import { Check, ChevronDown, Shield, ShieldAlert, ShieldCheck } from "lucide-react";
import type { ApprovalMode } from "../types";
import { cn } from "../helpers";

const OPTIONS: Array<{
  id: ApprovalMode;
  label: string;
  short: string;
  description: string;
}> = [
  {
    id: "auto_safe",
    label: "Sûr",
    short: "Sûr",
    description:
      "Lectures et web automatiques. Écritures, suppressions et commandes demandent ton accord.",
  },
  {
    id: "always_ask",
    label: "Tout demander",
    short: "Tout demander",
    description: "Chaque appel d'outil attend ton autorisation, même une lecture.",
  },
  {
    id: "auto_all",
    label: "Tout autoriser",
    short: "Tout autoriser",
    description:
      "Aucune confirmation. À réserver à un dossier jetable et à un modèle de confiance.",
  },
];

function Icon({ mode }: { mode: ApprovalMode }) {
  if (mode === "auto_all") return <ShieldAlert size={14} />;
  if (mode === "always_ask") return <Shield size={14} />;
  return <ShieldCheck size={14} />;
}

export function PermissionPicker({
  mode,
  onChange,
  disabled,
}: {
  mode: ApprovalMode;
  onChange: (mode: ApprovalMode) => void;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const current = OPTIONS.find((option) => option.id === mode) ?? OPTIONS[0];

  useEffect(() => {
    if (!open) return;
    const close = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const escape = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", close);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("mousedown", close);
      window.removeEventListener("keydown", escape);
    };
  }, [open]);

  return (
    <div className="permission-picker" ref={root}>
      <button
        type="button"
        className={cn("permission-pill", `permission-pill--${mode}`)}
        onClick={() => setOpen((value) => !value)}
        disabled={disabled}
        aria-haspopup="menu"
        aria-expanded={open}
        title="Modifier les autorisations de l'agent"
      >
        <Icon mode={mode} />
        {current.short}
        <ChevronDown size={12} className={cn("permission-pill__chevron", open && "is-open")} />
      </button>

      {open && (
        <div className="permission-popover" role="menu" aria-label="Autorisations de l'agent">
          <div className="permission-popover__head">
            <span>Autorisations de l'agent</span>
            <small>Pour les prochains appels</small>
          </div>
          {OPTIONS.map((option) => (
            <button
              type="button"
              key={option.id}
              role="menuitemradio"
              aria-checked={option.id === mode}
              className={cn("permission-option", option.id === mode && "is-active")}
              onClick={() => {
                onChange(option.id);
                setOpen(false);
              }}
            >
              <span className={cn("permission-option__icon", `is-${option.id}`)}>
                <Icon mode={option.id} />
              </span>
              <span className="permission-option__text">
                <span className="permission-option__label">{option.label}</span>
                <span className="permission-option__desc">{option.description}</span>
              </span>
              {option.id === mode && <Check size={14} className="permission-option__check" />}
            </button>
          ))}
          <div className="permission-popover__foot">
            Modifiable aussi dans Réglages → Agent &amp; sécurité
          </div>
        </div>
      )}
    </div>
  );
}
