import { CircleAlert, CircleCheck, X } from "lucide-react";
import { useT } from "../i18n";
import { useApp } from "../lib/store";
import { Button } from "./controls";
import { cx } from "./ui";

export function Toasts() {
  const toasts = useApp((s) => s.toasts);
  const dismiss = useApp((s) => s.dismiss);
  const { t } = useT();
  if (toasts.length === 0) return null;

  return (
    <div className="fixed right-4 bottom-4 z-50 flex w-96 flex-col gap-2">
      {toasts.map((toast) => {
        const error = toast.kind === "error";
        return (
          <div
            key={toast.id}
            role={error ? "alert" : "status"}
            className={cx(
              "flex items-start gap-2.5 rounded-xl border px-3.5 py-3 text-[12.5px] shadow-2xl shadow-shade",
              error ? "border-red-500/30 bg-elev" : "border-emerald-500/30 bg-elev",
            )}
          >
            {error ? (
              <CircleAlert size={15} className="mt-px shrink-0 text-red-400" />
            ) : (
              <CircleCheck size={15} className="mt-px shrink-0 text-emerald-400" />
            )}
            <div className="min-w-0 flex-1">
              <p className="selectable leading-relaxed break-words">{toast.text}</p>
              {toast.actions.length > 0 && (
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {toast.actions.map(({ label, run }, i) => (
                    <Button
                      key={label}
                      variant={i === 0 ? "primary" : "secondary"}
                      onClick={() => {
                        dismiss(toast.id);
                        run();
                      }}
                    >
                      {label}
                    </Button>
                  ))}
                </div>
              )}
            </div>
            <button
              type="button"
              title={t("common.close")}
              onClick={() => dismiss(toast.id)}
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
