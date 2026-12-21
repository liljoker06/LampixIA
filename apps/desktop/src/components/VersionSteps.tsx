import { openUrl } from "@tauri-apps/plugin-opener";
import { History, SearchX } from "lucide-react";
import { type Translator, useT } from "../i18n";
import type { ToolStep } from "../lib/types";
import { Failure, Line, type Shown, Spinning } from "./steps";

export const isVersionsTool = (tool: string) => tool === "software_versions";

/** The part of the steps' summary line about version checks: "2 version checks". */
export function versionsSummary(steps: ToolStep[], tn: Translator["tn"]): string[] {
  const count = steps.filter((s) => isVersionsTool(s.tool)).length;
  return count > 0 ? [tn("versions.lookups", count)] : [];
}

/**
 * A look-up in the software versions table: the product checked, opening its endoflife.date page.
 * A product the table doesn't have is no failure: the model was told, and the step says so.
 */
export function VersionStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t } = useT();
  const asked = step.input.trim();

  if (shown === "running" || shown === "waiting") {
    return <Line icon={<Spinning />}>{t("versions.checking", { product: asked })}</Line>;
  }
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("versions.failed", { product: asked })} />;

  const page = step.sources?.[0];
  if (!page) {
    return <Line icon={<SearchX size={12} className="shrink-0 text-faint" />}>{t("versions.notFound", { product: asked })}</Line>;
  }
  const product = page.title.trim() || asked;
  const body = (
    <>
      <History size={12} className="shrink-0 text-faint" />
      <span className="truncate">{t("versions.checked", { product })}</span>
      <span className="shrink-0 text-faint">· endoflife.date</span>
    </>
  );
  return (
    <li>
      {/^https?:\/\//i.test(page.url) ? (
        <button
          type="button"
          title={`${t("versions.sourceHint")}\n${page.url}`}
          onClick={() => void openUrl(page.url)}
          className="flex w-full min-w-0 items-center gap-1.5 text-left text-[12px] text-muted hover:text-text"
        >
          {body}
        </button>
      ) : (
        <span title={t("versions.sourceHint")} className="flex min-w-0 items-center gap-1.5 text-[12px] text-muted">
          {body}
        </span>
      )}
    </li>
  );
}
