import { CircleAlert, CircleCheck, CircleStop, LoaderCircle } from "lucide-react";
import { type ButtonHTMLAttributes, type Ref, useEffect, useState } from "react";
import { useT } from "../i18n";
import { duration } from "../lib/format";
import type { ThreadStatus } from "../lib/types";

export const cx = (...classes: (string | false | null | undefined)[]) =>
  classes.filter(Boolean).join(" ");

export function IconButton({
  className,
  type = "button",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { ref?: Ref<HTMLButtonElement> }) {
  return (
    <button
      type={type}
      {...props}
      className={cx(
        "inline-flex size-7 shrink-0 items-center justify-center rounded-md text-muted transition-colors",
        "hover:bg-hover hover:text-text disabled:pointer-events-none disabled:opacity-40",
        className,
      )}
    />
  );
}

const BADGE_COLORS = ["#f97316", "#38bdf8", "#a78bfa", "#34d399", "#f472b6", "#facc15", "#60a5fa"];

function initials(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  if (words.length === 0) return "?";
  const letters = words.length > 1 ? words[0][0] + words[1][0] : words[0].slice(0, 2);
  return letters.toUpperCase();
}

/** Small colored square with the project's initials; the color is stable per name. */
export function ProjectBadge({ name, large = false }: { name: string; large?: boolean }) {
  let hash = 0;
  for (const char of name) hash = (hash * 31 + char.codePointAt(0)!) >>> 0;
  const color = BADGE_COLORS[hash % BADGE_COLORS.length];
  return (
    <span
      className={cx(
        "inline-flex shrink-0 items-center justify-center rounded font-bold",
        large ? "size-5 text-[9px]" : "size-4 text-[8px]",
      )}
      style={{ backgroundColor: `${color}26`, color: `color-mix(in oklab, ${color} var(--badge-ink), black)` }}
    >
      {initials(name)}
    </span>
  );
}

export function StatusIcon({ status, size = 13 }: { status: ThreadStatus; size?: number }) {
  const { t } = useT();
  switch (status) {
    case "working":
      return (
        <LoaderCircle
          size={size}
          className="animate-spin text-accent"
          aria-label={t("chat.statusWorking")}
        />
      );
    case "done":
      return (
        <CircleCheck size={size} className="text-emerald-400/80" aria-label={t("chat.statusDone")} />
      );
    case "error":
      return <CircleAlert size={size} className="text-red-400" aria-label={t("chat.statusError")} />;
    case "stopped":
      return <CircleStop size={size} className="text-faint" aria-label={t("chat.statusStopped")} />;
    default:
      return null;
  }
}

/** Re-renders the caller every `intervalMs`, for clocks and relative times. */
export function useNow(intervalMs: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), intervalMs);
    return () => clearInterval(id);
  }, [intervalMs]);
  return now;
}

/** "18 s", counted since then. */
export function Elapsed({ since }: { since: number }) {
  const seconds = Math.max(0, Math.floor((useNow(1000) - since) / 1000));
  return <span className="tabular-nums">{duration(seconds * 1000)}</span>;
}
