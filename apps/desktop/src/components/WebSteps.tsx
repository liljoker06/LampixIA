import { openUrl } from "@tauri-apps/plugin-opener";
import { ChevronRight, CircleAlert, FileText, FolderOpen, Globe, History, Info, LoaderCircle, Search, Wrench } from "lucide-react";
import { type ReactNode, memo, useState } from "react";
import { useT } from "../i18n";
import type { Source, ToolStep } from "../lib/types";
import { FileStep, fileSummary, isFileTool } from "./FileSteps";
import { cx } from "./ui";
import { VersionStep, isVersionsTool, versionsSummary } from "./VersionSteps";

const isWebUrl = (url: string) => /^https?:\/\//i.test(url);

/** "example.org" from a page address; the text itself when it isn't an address. */
function siteOf(url: string): string {
  try {
    return new URL(url).hostname.replace(/^www\./i, "") || url;
  } catch {
    return url;
  }
}

/** Opens a page in the system browser: navigating the app window away would lose it. */
function openPage(url: string) {
  if (isWebUrl(url)) void openUrl(url);
}

/** How a step reads: a step still "running" (or "waiting") in an answer that is over was cut short. */
type Shown = "running" | "waiting" | "done" | "failed" | "rejected" | "stopped";

/**
 * What the model did on the web before answering, in order: a one-line summary that opens
 * onto the timeline. Open while the answer runs, closed once it is over, unless the user chose.
 */
export const WebSteps = memo(function WebSteps({ steps, running }: { steps: ToolStep[]; running: boolean }) {
  const { tn } = useT();
  const [open, setOpen] = useState<boolean | null>(null);
  // A change waiting for the user stays in sight until they decide.
  const waiting = running && steps.some((s) => s.status === "waiting");
  const shown = waiting || (open ?? running);
  const active = running && steps.some((s) => s.status === "running");

  const searches = steps.filter((s) => s.tool === "web_search").length;
  const pages = steps.filter((s) => s.tool === "fetch_url").length;
  const fileSteps = steps.filter((s) => isFileTool(s.tool)).length;
  const versionSteps = steps.filter((s) => isVersionsTool(s.tool)).length;
  const others = steps.length - searches - pages - fileSteps - versionSteps;
  const failed = steps.filter((s) => s.status === "failed").length;
  const summary = [
    searches > 0 && tn("web.searches", searches),
    pages > 0 && tn("web.pages", pages),
    ...fileSummary(steps, tn),
    ...versionsSummary(steps, tn),
    others > 0 && tn("web.otherSteps", others),
  ]
    .filter(Boolean)
    .join(" · ");

  return (
    <div className="flex flex-col gap-1.5">
      <button
        type="button"
        aria-expanded={shown}
        onClick={() => setOpen(!shown)}
        className="flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-text"
      >
        {/* While open, the running step shows its own spinner. */}
        {active && !shown ? (
          <LoaderCircle size={13} className="animate-spin" />
        ) : fileSteps === steps.length ? (
          <FolderOpen size={13} />
        ) : versionSteps === steps.length ? (
          // Looked up on this computer: no globe, which would say the web was used.
          <History size={13} />
        ) : (
          <Globe size={13} />
        )}
        <span>{summary}</span>
        {failed > 0 && <span className="text-red-300/70">· {tn("web.failed", failed)}</span>}
        <ChevronRight size={13} className={cx("transition-transform", shown && "rotate-90")} />
      </button>
      {shown && (
        <ol className="space-y-1 border-l border-line pl-3">
          {/* Ids the app makes up (`call00000`…) may come back in a later round: key by position too. */}
          {steps.map((step, i) => (
            <Step
              key={`${i}:${step.id}`}
              step={step}
              shown={(step.status === "running" || step.status === "waiting") && !running ? "stopped" : step.status}
            />
          ))}
        </ol>
      )}
    </div>
  );
});

function Step({ step, shown }: { step: ToolStep; shown: Shown }) {
  if (isFileTool(step.tool)) return <FileStep step={step} shown={shown} />;
  if (isVersionsTool(step.tool)) return <VersionStep step={step} shown={shown} />;
  if (step.tool === "web_search") return <SearchStep step={step} shown={shown} />;
  if (step.tool === "fetch_url") return <PageStep step={step} shown={shown} />;
  return <OtherStep step={step} shown={shown} />;
}

function SearchStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t, tn } = useT();
  const [open, setOpen] = useState(false);
  const query = step.input;

  if (shown === "running") return <Line icon={<Spinning />}>{t("web.searching", { query })}</Line>;
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("web.searchFailed", { query })} />;

  const results = step.sources ?? [];
  return (
    <li>
      <button
        type="button"
        disabled={results.length === 0}
        aria-expanded={results.length > 0 ? open : undefined}
        onClick={() => setOpen((v) => !v)}
        className="flex w-full min-w-0 items-center gap-1.5 text-left text-[12px] text-muted hover:text-text disabled:hover:text-muted"
      >
        <Search size={12} className="shrink-0 text-faint" />
        <span className="truncate" title={query}>
          {t("web.searched", { query })}
        </span>
        <span className="shrink-0 text-faint">· {tn("web.results", results.length)}</span>
        {results.length > 0 && (
          <ChevronRight size={12} className={cx("shrink-0 text-faint transition-transform", open && "rotate-90")} />
        )}
      </button>
      {open && (
        <ul className="mt-1 mb-1.5 space-y-0.5 pl-[18px]">
          {results.map((source, i) => (
            <li key={`${i}:${source.url}`}>
              <SourceLink source={source} />
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function PageStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t } = useT();
  const site = siteOf(step.input);

  if (shown === "running") {
    return (
      <Line icon={<Spinning />} title={step.input}>
        {t("web.reading", { site })}
      </Line>
    );
  }
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("web.readFailed", { site })} title={step.input} />;

  // The page itself, at the address it ended on (after redirects).
  const page = step.sources?.[0];
  const url = page?.url || step.input;
  const title = page?.title.trim() || siteOf(url);
  const body = (
    <>
      <FileText size={12} className="shrink-0 text-faint" />
      <span className="truncate">{t("web.read", { title })}</span>
      <span className="shrink-0 text-faint">· {siteOf(url)}</span>
    </>
  );
  return (
    <li>
      {isWebUrl(url) ? (
        <button
          type="button"
          title={url}
          onClick={() => openPage(url)}
          className="flex w-full min-w-0 items-center gap-1.5 text-left text-[12px] text-muted hover:text-text"
        >
          {body}
        </button>
      ) : (
        <span title={url} className="flex min-w-0 items-center gap-1.5 text-[12px] text-muted">
          {body}
        </span>
      )}
    </li>
  );
}

/** A tool this version doesn't know yet: its name and what it was given. */
function OtherStep({ step, shown }: { step: ToolStep; shown: Shown }) {
  const { t } = useT();
  const tool = step.tool;
  if (shown === "running") {
    return (
      <Line icon={<Spinning />} title={step.input}>
        {t("web.toolRunning", { tool })}
      </Line>
    );
  }
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("web.toolFailed", { tool })} title={step.input} />;
  return (
    <Line icon={<Wrench size={12} className="shrink-0 text-faint" />} title={step.input}>
      {t("web.toolDone", { tool })}
    </Line>
  );
}

/** A step that failed, with the backend's reason, or that the user stopped. */
function Failure({ step, shown, label, title }: { step: ToolStep; shown: Shown; label: string; title?: string }) {
  const { t } = useT();
  return (
    <li className="text-[12px]">
      <div title={title ?? step.input} className="flex min-w-0 items-center gap-1.5 text-red-300/75">
        <CircleAlert size={12} className="shrink-0" />
        <span className="truncate">{label}</span>
        {shown === "stopped" && <span className="shrink-0 text-faint">· {t("chat.stopped")}</span>}
      </div>
      {step.error && (
        <p className="selectable mt-0.5 pl-[18px] text-[11.5px] leading-relaxed break-words text-red-300/60">
          {step.error}
        </p>
      )}
    </li>
  );
}

function Line({ icon, title, children }: { icon: ReactNode; title?: string; children: ReactNode }) {
  return (
    <li title={title} className="flex min-w-0 items-center gap-1.5 text-[12px] text-muted">
      {icon}
      <span className="truncate">{children}</span>
    </li>
  );
}

function Spinning() {
  return <LoaderCircle size={12} className="shrink-0 animate-spin text-accent" />;
}

/** A search result: its title and site, opened in the browser. */
function SourceLink({ source }: { source: Source }) {
  const site = siteOf(source.url);
  const body = (
    <>
      <span className="truncate text-muted group-hover:text-text">{source.title.trim() || site}</span>
      <span className="shrink-0 text-faint">{site}</span>
    </>
  );
  return isWebUrl(source.url) ? (
    <button
      type="button"
      title={source.url}
      onClick={() => openPage(source.url)}
      className="group flex w-full min-w-0 items-baseline gap-2 text-left text-[11.5px]"
    >
      {body}
    </button>
  ) : (
    <span title={source.url} className="flex min-w-0 items-baseline gap-2 text-[11.5px]">
      {body}
    </span>
  );
}

/** Something to know about how the answer was made, e.g. that it was made without the web. */
export function WebNotice({ text }: { text: string }) {
  return (
    <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-amber-200/80">
      <Info size={13} className="mt-0.5 shrink-0" />
      {text}
    </p>
  );
}
