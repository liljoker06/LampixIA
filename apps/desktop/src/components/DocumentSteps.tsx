import { FileSearch, FileText } from "lucide-react";
import { type Translator, useT } from "../i18n";
import type { ToolStep } from "../lib/types";
import { Failure, Line, type Shown, Spinning } from "./steps";

export const isDocumentTool = (tool: string) => tool === "read_document";

/** The part of the steps' summary line about joined documents. */
export function documentSummary(steps: ToolStep[], tn: Translator["tn"]): string[] {
  const count = steps.filter((s) => isDocumentTool(s.tool)).length;
  return count > 0 ? [tn("pdf.lookups", count)] : [];
}

/** What was read in a document, or looked for: only pages come with a range. */
export function documentLabel(step: ToolStep, t: Translator["t"]): string {
  if (step.status === "running") return t("pdf.reading");
  const pages = step.files?.lines;
  if (pages) {
    return pages[0] === pages[1]
      ? t("pdf.readPage", { page: pages[0] })
      : t("pdf.readPages", { first: pages[0], last: pages[1] });
  }
  return t("pdf.searched", { words: step.input });
}

/** The model reading on in a PDF joined to the conversation. */
export function DocumentStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t, tn } = useT();
  if (shown === "running" || shown === "waiting") return <Line icon={<Spinning />}>{t("pdf.reading")}</Line>;
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("pdf.failed")} />;
  const read = !!step.files?.lines;
  const Icon = read ? FileText : FileSearch;
  return (
    <Line
      icon={<Icon size={12} className="shrink-0 text-faint" />}
      detail={read ? undefined : tn("files.matches", step.files?.count ?? 0)}
    >
      {documentLabel(step, t)}
    </Line>
  );
}
