import { useEffect, useRef, useState } from "react";
import { ArrowUp, ListChecks, Square } from "lucide-react";
import type { ApprovalMode } from "../types";
import { cn } from "../helpers";
import { PermissionPicker } from "./PermissionPicker";

interface Props {
  onSend: (text: string) => void;
  onStop: () => void;
  running: boolean;
  disabled: boolean;
  placeholder?: string;
  approvalMode: ApprovalMode;
  onApprovalModeChange: (mode: ApprovalMode) => void;
  planMode: boolean;
  onPlanModeChange: (enabled: boolean) => void;
}

export function Composer({
  onSend,
  onStop,
  running,
  disabled,
  placeholder,
  approvalMode,
  onApprovalModeChange,
  planMode,
  onPlanModeChange,
}: Props) {
  const [value, setValue] = useState("");
  const ref = useRef<HTMLTextAreaElement>(null);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [value]);

  useEffect(() => {
    if (!disabled) ref.current?.focus();
  }, [disabled]);

  const submit = () => {
    const text = value.trim();
    if (!text || running || disabled) return;
    onSend(text);
    setValue("");
  };

  return (
    <div className="composer-wrap">
      <div className={`composer ${disabled ? "is-disabled" : ""}`}>
        <textarea
          ref={ref}
          value={value}
          rows={1}
          placeholder={
            placeholder ??
            (disabled
              ? "Choisis un modèle et démarre le serveur pour discuter…"
              : "Écris un message, demande une action sur tes fichiers…")
          }
          onChange={(event) => setValue(event.target.value)}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
              !event.shiftKey &&
              !event.nativeEvent.isComposing
            ) {
              event.preventDefault();
              submit();
            }
          }}
          disabled={disabled}
        />
        <div className="composer__actions">
          {running ? (
            <button
              type="button"
              className="stop-button"
              onClick={onStop}
              title="Arrêter la génération"
            >
              <Square size={14} fill="currentColor" />
              Arrêter
            </button>
          ) : (
            <button
              type="button"
              className="send-button"
              onClick={submit}
              disabled={disabled || !value.trim()}
              title="Envoyer (Entrée)"
            >
              <ArrowUp size={18} />
            </button>
          )}
        </div>
      </div>
      <div className="composer__hint">
        <button
          type="button"
          className={cn("plan-toggle", planMode && "is-active")}
          onClick={() => onPlanModeChange(!planMode)}
          title="Mode plan : lecture seule, l'agent propose un plan sans modifier les fichiers"
        >
          <ListChecks size={12} />
          Plan
        </button>
        <PermissionPicker
          mode={approvalMode}
          onChange={onApprovalModeChange}
          disabled={disabled}
        />
        <span className="composer__hint-text">
          Entrée pour envoyer · Maj+Entrée pour un saut de ligne
        </span>
        <span className="composer__privacy">100 % local · Olala</span>
      </div>
    </div>
  );
}
