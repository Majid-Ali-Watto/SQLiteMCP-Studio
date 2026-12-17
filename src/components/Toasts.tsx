import { X } from "lucide-react";
import type { Toast } from "../hooks/useToasts";

const STYLES: Record<Toast["kind"], string> = {
  info: "border-zinc-700 bg-zinc-900",
  success: "border-emerald-700 bg-emerald-950",
  error: "border-red-700 bg-red-950",
  write: "border-amber-600 bg-amber-950",
};

export function Toasts({ toasts, onDismiss }: { toasts: Toast[]; onDismiss: (id: number) => void }) {
  return (
    <div className="pointer-events-none fixed right-4 bottom-12 z-50 flex w-96 max-w-[90vw] flex-col gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={`pointer-events-auto flex items-start gap-2 rounded-md border px-3 py-2 text-sm shadow-lg ${STYLES[t.kind]}`}
        >
          <span className="mono min-w-0 flex-1 break-words">{t.text}</span>
          <button
            className="shrink-0 text-zinc-400 hover:text-zinc-100"
            onClick={() => onDismiss(t.id)}
            aria-label="Dismiss"
          >
            <X size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}
