import { Brain, Eye, Scale, Wrench } from "lucide-react";
import { type Key, type Translator, useT } from "../i18n";
import type { CatalogInfo } from "../lib/types";
import { Pill } from "./controls";
import { cx } from "./ui";

/** Uses the catalog tags models with (a closed list, `mlops/catalog.yml`), in the order the filter shows them. */
const USES: Record<string, Key> = {
  general: "hub.useGeneral",
  coding: "hub.useCoding",
  reasoning: "hub.useReasoning",
  agents: "hub.useAgents",
  vision: "hub.useVision",
  writing: "hub.useWriting",
  multilingual: "hub.useMultilingual",
};

/** A use as the UI says it; one this version doesn't know reads as the catalog wrote it. */
export function labelOfUse(t: Translator["t"], use: string): string {
  const key = USES[use.toLowerCase()];
  if (key) return t(key);
  const words = use.replace(/[-_]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Known uses first, in a fixed order, then the others alphabetically. */
export function sortUses(uses: Iterable<string>): string[] {
  const order = Object.keys(USES);
  const rank = (use: string) => {
    const i = order.indexOf(use.toLowerCase());
    return i === -1 ? order.length : i;
  };
  return [...new Set(uses)].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
}

/**
 * What the catalog says a model can do: its license (open or restricted), whether it calls
 * tools (web search, files and software versions depend on it), sees images, reasons.
 */
export function CatalogBadges({ info, className }: { info: CatalogInfo; className?: string }) {
  const { t } = useT();
  const { capabilities, license } = info;
  return (
    <div className={cx("flex flex-wrap gap-1.5", className)}>
      {license && (
        <Pill
          title={[license.name ?? license.id, license.open ? null : t("hub.restrictedLicense")].filter(Boolean).join(" · ")}
          className={license.open ? "border-emerald-500/30 text-emerald-300/90" : "border-amber-500/30 text-amber-300/90"}
        >
          <Scale size={11} className="shrink-0" />
          {license.open ? t("hub.openLicense") : t("hub.restrictedLicense")}
        </Pill>
      )}
      {capabilities.tools ? (
        <Pill title={t("hub.toolsHint")}>
          <Wrench size={11} className="shrink-0" />
          {t("hub.tools")}
        </Pill>
      ) : (
        <Pill title={t("hub.noToolsHint")} className="border-amber-500/25 text-amber-300/80">
          <Wrench size={11} className="shrink-0" />
          {t("hub.noTools")}
        </Pill>
      )}
      {capabilities.vision && (
        <Pill title={t("hub.visionHint")}>
          <Eye size={11} className="shrink-0" />
          {t("hub.vision")}
        </Pill>
      )}
      {capabilities.reasoning && (
        <Pill title={t("hub.reasoningHint")}>
          <Brain size={11} className="shrink-0" />
          {t("hub.reasoning")}
        </Pill>
      )}
    </div>
  );
}

/** The uses a model is recommended for, as quiet tags. */
export function UseTags({ uses, className }: { uses: string[]; className?: string }) {
  const { t } = useT();
  if (uses.length === 0) return null;
  return (
    <div className={cx("flex flex-wrap gap-x-2 gap-y-0.5 text-[11px] text-faint", className)}>
      {sortUses(uses).map((use) => (
        <span key={use}>#{labelOfUse(t, use)}</span>
      ))}
    </div>
  );
}
