import { ChevronDown } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { useT } from "../i18n";
import { makerOf, useLogos } from "../lib/logos";
import type { ModelSummary, ThreadStatus } from "../lib/types";
import { IconButton, cx } from "./ui";

/** One block of the right panel, with an optional title, and a button at its end (`action`). */
export function Section({ title, action, children }: { title?: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="p-1.5">
      {(title || action) && (
        <div className="flex h-[26px] items-center gap-2 px-2 text-[11px] text-muted">
          <h2 className="min-w-0 flex-1 truncate">{title}</h2>
          {action}
        </div>
      )}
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

/** A name's colour, always the same. */
function colorOf(name: string): string {
  let hash = 0;
  for (const char of name) hash = (hash * 33 + char.codePointAt(0)!) >>> 0;
  return MODEL_COLORS[hash % MODEL_COLORS.length]!;
}

/** The logo of a model's maker, as Hugging Face shows it today; its initial when it has none. */
export function MakerLogo({ model }: { model: Pick<ModelSummary, "id" | "author" | "baseModel"> }) {
  const maker = makerOf(model);
  const logo = useLogos((s) => s.logos[maker]);
  useEffect(() => {
    void useLogos.getState().load(maker);
  }, [maker]);
  // White under it, in every theme: many are drawn in black on nothing.
  if (logo) {
    return <img src={logo} alt={maker} title={maker} className="size-9 shrink-0 rounded-lg border border-line bg-white object-contain" />;
  }
  return (
    <span
      role="img"
      aria-label={maker}
      title={maker}
      className={cx("flex size-9 shrink-0 items-center justify-center rounded-lg text-[15px] font-semibold uppercase", colorOf(maker))}
    >
      {maker.slice(0, 1)}
    </span>
  );
}

/** A model's icon: its family's initial, in the family's colour; a dot while it answers. */
export function ModelIcon({ model, status }: { model: string; status?: ThreadStatus }) {
  const { t } = useT();
  const family = familyOf(model);
  const working = status === "working";
  const label = working ? `${model} · ${t("chat.statusWorking")}` : model;
  return (
    <span role="img" aria-label={label} title={label} className="relative inline-flex shrink-0">
      <span
        className={cx(
          "flex size-3.5 items-center justify-center rounded-full text-[8.5px] leading-none font-bold uppercase",
          colorOf(family),
        )}
      >
        {family.slice(0, 1)}
      </span>
      {working && <span className="absolute -right-0.5 -bottom-0.5 size-1.5 animate-pulse rounded-full bg-accent" />}
    </span>
  );
}
