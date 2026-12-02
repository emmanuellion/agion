import { Dialog } from "./Dialog";

export interface Confirmation {
  title: string;
  body: string;
  /** Names the action, never a bare "OK". */
  confirmLabel: string;
  danger?: boolean;
  onConfirm: () => void;
}

export function ConfirmDialog({
  request,
  onClose,
}: {
  request: Confirmation;
  onClose: () => void;
}) {
  return (
    <Dialog label={request.title} onClose={onClose} className="confirm">
      <h2>{request.title}</h2>
      <p>{request.body}</p>
      <div className="dialog__actions">
        <button type="button" className="button" onClick={onClose} data-autofocus>
          Annuler
        </button>
        <button
          type="button"
          className={request.danger ? "button button--danger" : "button button--primary"}
          onClick={() => {
            onClose();
            request.onConfirm();
          }}
        >
          {request.confirmLabel}
        </button>
      </div>
    </Dialog>
  );
}
