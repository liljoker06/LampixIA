import { CircleAlert, X } from "lucide-react";
import { useApp } from "../lib/store";

export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  const dismiss = useApp((s) => s.dismiss);
  if (toasts.length === 0) return null;

  return (
    <div className="fixed right-4 bottom-4 z-50 flex w-96 flex-col gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          role="alert"
          className="flex items-start gap-2.5 rounded-xl border border-red-500/30 bg-[#1c1214] px-3.5 py-3 text-[12.5px] shadow-2xl shadow-black/60"
        >
          <CircleAlert size={15} className="mt-px shrink-0 text-red-400" />
          <p className="selectable min-w-0 flex-1 leading-relaxed break-words">{t.text}</p>
          <button
            type="button"
            title="Fermer"
            onClick={() => dismiss(t.id)}
            className="shrink-0 text-muted hover:text-text"
          >
            <X size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}
