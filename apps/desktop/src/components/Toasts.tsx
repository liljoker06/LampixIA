import { CircleAlert, CircleCheck, X } from "lucide-react";
import { useApp } from "../lib/store";
import { cx } from "./ui";

export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  const dismiss = useApp((s) => s.dismiss);
  if (toasts.length === 0) return null;

  return (
    <div className="fixed right-4 bottom-4 z-50 flex w-96 flex-col gap-2">
      {toasts.map((t) => {
        const error = t.kind === "error";
        return (
          <div
            key={t.id}
            role={error ? "alert" : "status"}
            className={cx(
              "flex items-start gap-2.5 rounded-xl border px-3.5 py-3 text-[12.5px] shadow-2xl shadow-black/60",
              error ? "border-red-500/30 bg-[#1c1214]" : "border-emerald-500/30 bg-[#111a16]",
            )}
          >
            {error ? (
              <CircleAlert size={15} className="mt-px shrink-0 text-red-400" />
            ) : (
              <CircleCheck size={15} className="mt-px shrink-0 text-emerald-400" />
            )}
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
        );
      })}
    </div>
  );
}
