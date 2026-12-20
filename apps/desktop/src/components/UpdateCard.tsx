import { openUrl } from "@tauri-apps/plugin-opener";
import { CircleFadingArrowUp, ExternalLink, LoaderCircle, RefreshCw, TriangleAlert } from "lucide-react";
import { useT } from "../i18n";
import { isFinal, useEngines } from "../lib/engines";
import { bytes } from "../lib/format";
import type { Progress } from "../lib/types";
import { releaseUrl, useUpdates } from "../lib/updates";
import { Button, ProgressBar, progressText } from "./controls";

/**
 * A new LampixIA: the offer to install it, then the download and the install. Sits at the
 * bottom of the sidebar, where it hides nothing, until the user installs it or puts it off
 * with "Later".
 */
export function UpdateCard() {
  const { t, tn } = useT();
  const available = useUpdates((s) => s.available);
  const installing = useUpdates((s) => s.installing);
  const progress = useUpdates((s) => s.progress);
  const installError = useUpdates((s) => s.installError);
  const install = useUpdates((s) => s.install);
  const dismiss = useUpdates((s) => s.dismiss);
  // A number, not a filtered list: a new array on every call would re-render forever.
  const running = useEngines((s) => s.tasks.filter((task) => !isFinal(task)).length);
  if (!available) return null;

  const { version, currentVersion } = available;
  const bar: Progress | null = progress ? { message: "", done: progress.downloaded, total: progress.total } : null;
  // "1.2 / 45 MB · 3%", or only the bytes received when the size is unknown.
  const measured = progress && (progressText(bar) ?? t("updates.downloaded", { size: bytes(progress.downloaded) }));

  return (
    <div
      role="status"
      className="flex items-start gap-2.5 rounded-lg border border-accent/30 bg-accent/5 px-3 py-2.5 text-[12.5px]"
    >
      <span className="mt-px shrink-0 text-accent">
        {installing ? <LoaderCircle size={15} className="animate-spin" /> : <CircleFadingArrowUp size={15} />}
      </span>

      <div className="min-w-0 flex-1 leading-relaxed">
        {installing ? (
          <>
            <p className="font-medium text-text">
              {installing === "downloading" ? t("updates.downloading", { version }) : t("updates.installing")}
            </p>
            <div className="mt-2">
              <ProgressBar progress={installing === "downloading" ? bar : null} />
            </div>
            {installing === "downloading" && measured && <p className="mt-1.5 font-mono text-[10.5px] text-faint">{measured}</p>}
          </>
        ) : (
          <>
            <p className="font-medium text-text">{t("updates.available", { version })}</p>
            {installError ? (
              // The backend's sentence already says what failed: "Couldn't download the update: …".
              <p className="selectable mt-1 flex items-start gap-1.5 text-[12px] break-words text-red-300/90">
                <TriangleAlert size={13} className="mt-0.5 shrink-0" />
                <span className="min-w-0">{installError}</span>
              </p>
            ) : (
              <p className="mt-0.5 text-muted">
                {t("updates.youHave", { version: currentVersion })}{" "}
                <button
                  type="button"
                  onClick={() => void openUrl(releaseUrl(version))}
                  className="inline-flex items-center gap-0.5 text-accent underline underline-offset-2"
                >
                  {t("updates.whatsNew")} <ExternalLink size={10} />
                </button>
              </p>
            )}
            {running > 0 && (
              <p className="mt-2 flex items-start gap-1.5 text-[12px] text-amber-200/90">
                <TriangleAlert size={13} className="mt-0.5 shrink-0" />
                {tn("updates.tasksInterrupted", running)}
              </p>
            )}
            <div className="mt-3 flex gap-2">
              <Button
                variant="primary"
                icon={installError ? <RefreshCw size={12} /> : undefined}
                onClick={() => void install()}
              >
                {installError ? t("common.retry") : t("updates.updateAndRestart")}
              </Button>
              <Button variant="ghost" onClick={dismiss}>
                {t("updates.later")}
              </Button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}
