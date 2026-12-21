import { Brain, Check, ChevronDown, ChevronRight, Copy, LoaderCircle } from "lucide-react";
import { Fragment, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { duration } from "../lib/format";
import type { Message, Thread } from "../lib/types";
import { CompactionMark } from "./Compaction";
import { Markdown } from "./Markdown";
import { PlanActions } from "./ModeMenu";
import { cx } from "./ui";
import { WebNotice, WebSteps } from "./WebSteps";

export function MessageList({ thread }: { thread: Thread }) {
  const scroller = useRef<HTMLDivElement>(null);
  const stickToBottom = useRef(true);
  const shownThread = useRef<string | null>(null);
  const last = thread.messages.at(-1);
  // While `/compact` runs, the last answer is over: only one without a duration is being written.
  const running = thread.status === "working" && last?.durationMs === undefined;
  const compactions = thread.compactions ?? [];

  // Follow the answer as it streams, unless the user scrolled up to read.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (!el) return;
    if (shownThread.current !== thread.id) {
      shownThread.current = thread.id;
      stickToBottom.current = true;
    }
    if (stickToBottom.current) el.scrollTop = el.scrollHeight;
  }, [thread.id, thread.messages.length, last?.content, last?.reasoning, last?.steps, last?.notice, compactions.length]);

  function onScroll() {
    const el = scroller.current!;
    stickToBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
  }

  return (
    <div ref={scroller} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto">
      <div className="mx-auto flex max-w-3xl flex-col gap-7 px-6 pt-4 pb-8">
        {thread.messages.map((m) => (
          <Fragment key={m.id}>
            {m.role === "user" ? (
              <UserMessage message={m} />
            ) : (
              <AssistantMessage
                message={m}
                running={running && m.id === last?.id}
                compacting={!!thread.compacting && m.id === last?.id}
                canCarryOut={m.id === last?.id && !thread.parent}
              />
            )}
            {compactions
              .filter((c) => c.through === m.id)
              .map((c) => (
                <CompactionMark key={c.id} compaction={c} />
              ))}
          </Fragment>
        ))}
      </div>
    </div>
  );
}

/** A message with more than this (code or logs pasted in) starts folded. */
const LONG_MESSAGE = { lines: 14, chars: 1200 };

function UserMessage({ message }: { message: Message }) {
  const [open, setOpen] = useState(false);
  const { t } = useT();
  const text = message.content;
  const long = text.length > LONG_MESSAGE.chars || text.split("\n").length > LONG_MESSAGE.lines;
  return (
    <div className="ml-auto max-w-[80%] rounded-2xl bg-elev px-4 py-2.5 leading-relaxed">
      <div className={cx("selectable break-words whitespace-pre-wrap", long && !open && "line-clamp-[8]")}>{text}</div>
      {long && (
        <button
          type="button"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
          className="mt-1.5 flex items-center gap-1 text-[12px] text-muted hover:text-text"
        >
          <ChevronDown size={13} className={cx("transition-transform", open && "rotate-180")} />
          {t(open ? "chat.showLess" : "chat.showMore")}
        </button>
      )}
    </div>
  );
}

function AssistantMessage({
  message,
  running,
  compacting,
  canCarryOut,
}: {
  message: Message;
  running: boolean;
  /** The conversation is being summarised first, to make room for this answer. */
  compacting: boolean;
  /** The end of a conversation with the user: a plan can still be carried out. */
  canCarryOut: boolean;
}) {
  const [showReasoning, setShowReasoning] = useState(false);
  const { t } = useT();
  const steps = message.steps;
  // While a step runs (or a change or a command waits for the user), its own line shows the activity.
  const stepRunning = running && !!steps?.some((s) => s.status === "running" || s.status === "waiting");
  const waiting = running && !message.content && !stepRunning;
  const hasReasoning = !!message.reasoning;

  return (
    <div className="flex flex-col gap-2.5">
      {(waiting || hasReasoning) && (
        <button
          type="button"
          disabled={!hasReasoning}
          onClick={() => setShowReasoning((v) => !v)}
          className="flex items-center gap-1.5 self-start text-[12px] text-muted hover:text-text disabled:hover:text-muted"
        >
          {waiting ? <LoaderCircle size={13} className="animate-spin" /> : <Brain size={13} />}
          <span>
            {waiting
              ? hasReasoning
                ? t("chat.thinking")
                : compacting
                  ? t("compact.running")
                  : t("chat.waiting")
              : t("chat.reasoning")}
          </span>
          {hasReasoning && (
            <ChevronRight
              size={13}
              className={cx("transition-transform", showReasoning && "rotate-90")}
            />
          )}
        </button>
      )}
      {showReasoning && hasReasoning && (
        <div className="selectable border-l border-line pl-3 text-[12px] leading-relaxed whitespace-pre-wrap text-muted">
          {message.reasoning}
        </div>
      )}

      {steps && steps.length > 0 && <WebSteps steps={steps} running={running} />}
      {message.notice && <WebNotice text={message.notice} />}

      {message.content && <Markdown text={message.content} />}

      {message.error && (
        <div className="selectable rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-2 text-[12px] text-red-300">
          {message.error}
        </div>
      )}

      {!running && canCarryOut && message.plan && message.content && !message.error && <PlanActions />}
      {!running && <MessageMeta message={message} />}
    </div>
  );
}

function MessageMeta({ message }: { message: Message }) {
  const [copied, setCopied] = useState(false);
  const { t } = useT();
  const stopped = message.durationMs !== undefined && !message.error && !message.content;

  async function copy() {
    await navigator.clipboard.writeText(message.content);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  }

  return (
    <div className="flex items-center gap-2 text-[11px] text-faint">
      {message.model && <span>{message.model.model}</span>}
      {message.durationMs !== undefined && <span>· {duration(message.durationMs)}</span>}
      {stopped && <span>· {t("chat.stopped")}</span>}
      {message.content && (
        <button
          type="button"
          title={t("chat.copyAnswer")}
          onClick={() => void copy()}
          className="rounded p-0.5 hover:text-text"
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
        </button>
      )}
    </div>
  );
}
