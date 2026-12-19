import { CircleCheck, CircleExclamationPoint, Info, X } from 'lucide-react';
import type { ToastItem, ToastKind } from '../types';

interface ToastRegionProps {
  toasts: ToastItem[];
  onDismiss: (id: string) => void;
}

function ToastIcon({ kind }: { kind: ToastKind }) {
  if (kind === 'success') return <CircleCheck size={18} strokeWidth={2.3} aria-hidden="true" />;
  if (kind === 'error') return <CircleExclamationPoint size={18} strokeWidth={2.3} aria-hidden="true" />;
  return <Info size={18} strokeWidth={2.3} aria-hidden="true" />;
}

export function ToastRegion({ toasts, onDismiss }: ToastRegionProps) {
  return (
    <div className="toast-region" aria-live="polite" aria-atomic="false">
      {toasts.map((toast) => (
        <div key={toast.id} className={`toast toast-${toast.kind}`} role={toast.kind === 'error' ? 'alert' : 'status'}>
          <span className="toast-icon">
            <ToastIcon kind={toast.kind} />
          </span>
          <span className="toast-message">{toast.message}</span>
          {toast.action && (
            <button
              type="button"
              className="toast-action"
              onClick={() => {
                onDismiss(toast.id);
                toast.action?.onClick();
              }}
            >
              {toast.action.label}
            </button>
          )}
          <button
            type="button"
            className="toast-close"
            aria-label="Hinweis schließen"
            onClick={() => onDismiss(toast.id)}
          >
            <X size={14} strokeWidth={2.4} aria-hidden="true" />
          </button>
        </div>
      ))}
    </div>
  );
}
