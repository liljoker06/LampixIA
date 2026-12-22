import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ChevronRight,
  FileText,
  FolderOpen,
  Globe,
  History,
  Info,
  LoaderCircle,
  type LucideIcon,
  Network,
  Search,
  SquareTerminal,
  Wrench,
} from "lucide-react";
import { memo, useState } from "react";
import { useT } from "../i18n";
import { siteOf } from "../lib/format";
import { useApp } from "../lib/store";
import type { Source, ToolStep } from "../lib/types";
import { AgentStep, agentSummary, isAgentTool } from "./AgentSteps";
import { CommandStep, FollowStep, commandSummary, isCommandTool, isFollowTool } from "./CommandSteps";
import { DocumentStep, documentSummary, isDocumentTool } from "./DocumentSteps";
import { FileStep, fileSummary, isFileTool } from "./FileSteps";
import { Failure, Line, type Shown, Spinning } from "./steps";
import { cx } from "./ui";
import { VersionStep, isVersionsTool, versionsSummary } from "./VersionSteps";

const isWebUrl = (url: string) => /^https?:\/\//i.test(url);

/** Opens a page in the system browser: navigating the app window away would lose it. */
function openPage(url: string) {
  if (isWebUrl(url)) void openUrl(url);
}

const isWebTool = (tool: string) => tool === "web_search" || tool === "fetch_url";
const KINDS: [(tool: string) => boolean, LucideIcon][] = [
  [isFileTool, FolderOpen],
  [(tool) => isCommandTool(tool) || isFollowTool(tool), SquareTerminal],
  [isAgentTool, Network],
  [isVersionsTool, History],
  [isDocumentTool, FileText],
];

/** What the steps were about, at a glance. The globe says that the web was used: only then. */
function iconOf(steps: ToolStep[]): LucideIcon {
  if (steps.some((s) => isWebTool(s.tool))) return Globe;
  return KINDS.find(([isKind]) => steps.every((s) => isKind(s.tool)))?.[1] ?? Wrench;
}

/**
 * What the model did before answering, in order: a one-line summary that opens onto the
 * timeline. Open while the answer runs, closed once it is over, unless the user chose.
 */
export const WebSteps = memo(function WebSteps({ steps, running }: { steps: ToolStep[]; running: boolean }) {
  const { tn } = useT();
  const [open, setOpen] = useState<boolean | null>(null);
  const agentWaits = useApp((s) =>
    steps.some((step) => step.agents?.some((agent) => s.threads.find((t) => t.id === agent.threadId)?.waiting)),
  );
  // A change or a command waiting for the user, a sub-agent's too, stays in sight until they decide.
  const waiting = running && (agentWaits || steps.some((s) => s.status === "waiting"));
  const shown = waiting || (open ?? running);
  const active = running && steps.some((s) => s.status === "running");

  const searches = steps.filter((s) => s.tool === "web_search").length;
  const pages = steps.filter((s) => s.tool === "fetch_url").length;
  const others = steps.filter((s) => !isWebTool(s.tool) && !KINDS.some(([isKind]) => isKind(s.tool))).length;
  const failed = steps.filter((s) => s.status === "failed").length;
  const summary = [
    searches > 0 && tn("web.searches", searches),
    pages > 0 && tn("web.pages", pages),
    ...fileSummary(steps, tn),
    ...commandSummary(steps, tn),
    ...agentSummary(steps, tn),
    ...documentSummary(steps, tn),
    ...versionsSummary(steps, tn),
    others > 0 && tn("web.otherSteps", others),
  ]
    .filter(Boolean)
    .join(" · ");
  const Icon = iconOf(steps);

  return (
    <div className="flex flex-col gap-1.5">
      <button
        type="button"
        aria-expanded={shown}
        onClick={() => setOpen(!shown)}
        className="flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-text"
      >
        {/* While open, the running step shows its own spinner. */}
        {active && !shown ? <LoaderCircle size={13} className="animate-spin" /> : <Icon size={13} />}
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
  if (isCommandTool(step.tool)) return <CommandStep step={step} shown={shown} />;
  if (isFollowTool(step.tool)) return <FollowStep step={step} shown={shown} />;
  if (isAgentTool(step.tool)) return <AgentStep step={step} shown={shown} />;
  if (isDocumentTool(step.tool)) return <DocumentStep step={step} shown={shown} />;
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
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("web.readFailed", { site })} />;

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
  if (shown !== "done") return <Failure step={step} shown={shown} label={t("web.toolFailed", { tool })} />;
  return (
    <Line icon={<Wrench size={12} className="shrink-0 text-faint" />} title={step.input}>
      {t("web.toolDone", { tool })}
    </Line>
  );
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
