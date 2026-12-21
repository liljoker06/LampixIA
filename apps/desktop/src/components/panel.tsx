import { ChevronDown } from "lucide-react";
import type { ReactNode } from "react";
import { useT } from "../i18n";
import type { ThreadStatus } from "../lib/types";
import { IconButton, cx } from "./ui";

/** One block of the right panel, with an optional title. */
export function Section({ title, children }: { title?: string; children: ReactNode }) {
  return (
    <section className="p-1.5">
      {title && <h2 className="flex h-[26px] items-center px-2 text-[11px] text-muted">{title}</h2>}
      {children}
    </section>
  );
}

/**
 * A line of the right panel: an icon, then anything, and small buttons at its end (`action`).
 * A button itself when it has `onClick`.
 */
export function Row({
  icon,
  title,
  onClick,
  disabled = false,
  action,
  children,
}: {
  icon: ReactNode;
  title?: string;
  onClick?: () => void;
  disabled?: boolean;
  action?: ReactNode;
  children: ReactNode;
}) {
  const className = "flex h-full min-w-0 flex-1 items-center gap-2.5 px-2 text-left";
  const content = (
    <>
      <span className="flex w-4 shrink-0 justify-center text-muted">{icon}</span>
      {children}
    </>
  );
  return (
    <div className={cx("group flex h-[26px] items-center rounded-md text-text", onClick && !disabled && "hover:bg-hover")}>
      {onClick ? (
        <button
          type="button"
          title={title}
          disabled={disabled}
          onClick={onClick}
          className={cx(className, "rounded-md disabled:opacity-45")}
        >
          {content}
        </button>
      ) : (
        <div title={title} className={className}>
          {content}
        </div>
      )}
      {action}
    </div>
  );
}

/** The chevron at the end of a row that opens more below it. */
export function Expand({ open, title, onClick }: { open: boolean; title: string; onClick: () => void }) {
  return (
    <IconButton className="size-6" title={title} aria-expanded={open} onClick={onClick}>
      <ChevronDown size={13} className={cx("transition-transform", open && "rotate-180")} />
    </IconButton>
  );
}

const MODEL_COLORS = [
  "bg-sky-500/20 text-sky-300",
  "bg-emerald-500/20 text-emerald-300",
  "bg-amber-500/20 text-amber-300",
];

/** "qwen" for "unsloth/Qwen3.5-9B-GGUF": the versions of a model look alike. */
function familyOf(model: string): string {
  const name = model.split("/").pop() ?? model;
  return (/\p{L}+/u.exec(name)?.[0] ?? name).toLowerCase();
}

/** A model's icon: its family's initial, in the family's colour; a dot while it answers. */
export function ModelIcon({ model, status }: { model: string; status?: ThreadStatus }) {
  const { t } = useT();
  const family = familyOf(model);
  let hash = 0;
  for (const char of family) hash = (hash * 33 + char.codePointAt(0)!) >>> 0;
  const working = status === "working";
  const label = working ? `${model} · ${t("chat.statusWorking")}` : model;
  return (
    <span role="img" aria-label={label} title={label} className="relative inline-flex shrink-0">
      <span
        className={cx(
          "flex size-3.5 items-center justify-center rounded-full text-[8.5px] leading-none font-bold uppercase",
          MODEL_COLORS[hash % MODEL_COLORS.length],
        )}
      >
        {family.slice(0, 1)}
      </span>
      {working && <span className="absolute -right-0.5 -bottom-0.5 size-1.5 animate-pulse rounded-full bg-accent" />}
    </span>
  );
}
