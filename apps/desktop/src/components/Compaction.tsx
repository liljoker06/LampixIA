import { ChevronRight, FoldVertical } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { filled, useCompact } from "../lib/compact";
import { useFiles } from "../lib/files";
import { count, percent } from "../lib/format";
import { useMode } from "../lib/mode";
import { useApp } from "../lib/store";
import type { Compaction, ContextUsage } from "../lib/types";
import { useWeb } from "../lib/web";
import { Button } from "./controls";
import { Markdown } from "./Markdown";
import { cx } from "./ui";

/** How full the model's context is; click to compact the conversation or change the setting. */
export function ContextGauge({ threadId }: { threadId: string }) {
  const { t } = useT();
  const usage = useUsage(threadId);
  const running = useApp((s) => s.threads.find((thread) => thread.id === threadId)?.status === "working");
  const compact = useApp((s) => s.compact);
  const auto = useCompact((s) => s.auto);
  const setAuto = useCompact((s) => s.setAuto);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  // Like the hardware panel: open until a click elsewhere or Escape.
  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  if (!usage) return null;
  const share = filled(usage);
  const full = usage.limit !== null && usage.used >= usage.limit;

  return (
    <div ref={root} className="shrink-0 @2xl:relative">
      <button
        type="button"
        aria-expanded={open}
        aria-haspopup="dialog"
        title={t("compact.gauge")}
        onClick={() => setOpen((value) => !value)}
        className={cx(
          "flex items-center gap-1.5 rounded-md px-2 py-1 text-[12px] tabular-nums transition-colors hover:bg-hover",
          full ? "text-amber-300" : "text-faint hover:text-muted",
        )}
      >
        <Ring share={share ?? 0} />
        <span>{share === null ? count(usage.used) : percent(share)}</span>
      </button>

      {open && (
        <div
          role="dialog"
          aria-label={t("compact.title")}
          className="absolute right-0 bottom-full z-30 mb-2 w-80 rounded-xl border border-line bg-elev p-3 text-[12px] shadow-2xl shadow-shade"
        >
          <div className="text-[11px] text-faint">{t("compact.title")}</div>
          <div className="mt-1 text-text">
            {usage.window !== null
              ? t("compact.used", { used: count(usage.used), window: count(usage.window) })
              : t("compact.usedOnly", { used: count(usage.used) })}
          </div>
          {share !== null ? (
            <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-bg">
              <div
                className={cx("h-full rounded-full", full ? "bg-amber-400" : "bg-accent")}
                style={{ width: `${Math.max(2, share * 100)}%` }}
              />
            </div>
          ) : (
            <p className="mt-1.5 leading-relaxed text-faint">{t("compact.unknown")}</p>
          )}
          <p className="mt-2.5 leading-relaxed text-muted">{t("compact.explain")}</p>

          <label className="mt-3 flex cursor-pointer items-start gap-2">
            <input
              type="checkbox"
              checked={auto}
              onChange={(e) => setAuto(e.target.checked)}
              className="mt-0.5 accent-accent"
            />
            <span>
              {t("compact.auto")}
              <span className="block text-[11px] text-faint">{t("compact.autoHint")}</span>
            </span>
          </label>

          <Button
            className="mt-3 w-full justify-center"
            disabled={running || !usage.canCompact}
            onClick={() => {
              setOpen(false);
              void compact(null);
            }}
          >
            <FoldVertical size={13} />
            {t("compact.now")}
          </Button>
          {!running && !usage.canCompact && (
            <p className="mt-1.5 text-[11px] leading-relaxed text-faint">{t("compact.nothing")}</p>
          )}
        </div>
      )}
    </div>
  );
}

/** Measured again after each answer and summary, and when the model or the tools change. */
function useUsage(threadId: string): ContextUsage | null {
  const model = useApp((s) => s.model);
  const running = useApp((s) => s.threads.find((thread) => thread.id === threadId)?.status === "working");
  const messages = useApp((s) => s.details[threadId]?.messages.length ?? 0);
  const compactions = useApp((s) => s.details[threadId]?.compactions?.length ?? 0);
  const web = useWeb((s) => s.enabled);
  const files = useFiles((s) => s.enabled);
  const mode = useMode((s) => s.mode);
  const agents = useMode((s) => s.agents);
  const [usage, setUsage] = useState<{ threadId: string; value: ContextUsage } | null>(null);

  useEffect(() => {
    if (!model || messages === 0) return;
    let current = true;
    api.contextUsage(threadId, model, { web, files, agents, mode }).then(
      (value) => {
        if (current) setUsage({ threadId, value });
      },
      () => {
        if (current) setUsage(null); // e.g. the model was unloaded: no gauge rather than a wrong one
      },
    );
    return () => {
      current = false;
    };
  }, [threadId, model, running, messages, compactions, web, files, agents, mode]);

  return usage?.threadId === threadId && messages > 0 ? usage.value : null;
}

function Ring({ share }: { share: number }) {
  const around = 2 * Math.PI * 5;
  return (
    <svg viewBox="0 0 14 14" className="size-3.5 -rotate-90" aria-hidden="true">
      <circle cx="7" cy="7" r="5" fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
      <circle
        cx="7"
        cy="7"
        r="5"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeDasharray={`${share * around} ${around}`}
      />
    </svg>
  );
}

/** Where the conversation was compacted: what the model now reads instead of the messages above. */
export function CompactionMark({ compaction }: { compaction: Compaction }) {
  const [open, setOpen] = useState(false);
  const { t } = useT();
  const sizes = { before: count(compaction.tokensBefore), after: count(compaction.tokensAfter) };

  return (
    <div>
      <div className="flex items-center gap-3 text-[11.5px] text-faint">
        <span className="h-px flex-1 bg-line" />
        <button
          type="button"
          aria-expanded={open}
          title={open ? t("compact.hide") : t("compact.show")}
          onClick={() => setOpen((value) => !value)}
          className="flex items-center gap-1.5 rounded-md px-1.5 py-0.5 hover:bg-hover hover:text-muted"
        >
          <FoldVertical size={12} />
          {compaction.auto ? t("compact.doneAuto") : t("compact.done")}
          <span className="tabular-nums">· {t("compact.sizes", sizes)}</span>
          <ChevronRight size={12} className={cx("transition-transform", open && "rotate-90")} />
        </button>
        <span className="h-px flex-1 bg-line" />
      </div>
      {open && (
        <div className="mt-2.5 rounded-xl border border-line bg-panel px-4 py-3">
          <p className="mb-2 text-[11.5px] text-faint">{t("compact.markHint")}</p>
          <Markdown text={compaction.summary} />
        </div>
      )}
    </div>
  );
}
