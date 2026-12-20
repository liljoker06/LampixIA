import { LoaderCircle } from "lucide-react";
import type { ButtonHTMLAttributes, ReactNode } from "react";
import { bytes, bytesPair, percent } from "../lib/format";
import type { Device, Fit, Progress, Verdict } from "../lib/types";
import { cx } from "./ui";

type Variant = "primary" | "secondary" | "ghost" | "danger";

const VARIANTS: Record<Variant, string> = {
  primary: "bg-accent font-medium text-black hover:bg-amber-400",
  secondary: "border border-line bg-elev text-text hover:bg-hover",
  ghost: "text-muted hover:bg-hover hover:text-text",
  danger: "border border-line text-red-300 hover:border-red-500/40 hover:bg-red-500/10",
};

export function Button({
  variant = "secondary",
  icon,
  busy = false,
  className,
  children,
  disabled,
  type = "button",
  ...props
}: ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; icon?: ReactNode; busy?: boolean }) {
  return (
    <button
      type={type}
      {...props}
      disabled={disabled || busy}
      className={cx(
        "inline-flex h-7 shrink-0 items-center justify-center gap-1.5 rounded-md px-2.5 text-[12px] transition-colors",
        "disabled:pointer-events-none disabled:opacity-40",
        VARIANTS[variant],
        className,
      )}
    >
      {busy ? <LoaderCircle size={13} className="animate-spin" /> : icon}
      {children}
    </button>
  );
}

export interface Option<T extends string | number> {
  value: T;
  label: ReactNode;
  title?: string;
  disabled?: boolean;
}

/** A row of mutually exclusive buttons. */
export function Segmented<T extends string | number>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: Option<T>[];
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex shrink-0 rounded-lg border border-line bg-panel p-0.5">
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          role="radio"
          aria-checked={o.value === value}
          title={o.title}
          disabled={o.disabled}
          onClick={() => onChange(o.value)}
          className={cx(
            "h-6 rounded-md px-2.5 text-[12px] transition-colors disabled:pointer-events-none disabled:opacity-40",
            o.value === value ? "bg-elev text-text shadow-sm shadow-black/40" : "text-muted hover:text-text",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Select<T extends string | number>({
  value,
  options,
  onChange,
  label,
  className,
}: {
  value: T;
  options: Option<T>[];
  onChange: (value: T) => void;
  label: string;
  className?: string;
}) {
  return (
    <select
      aria-label={label}
      title={label}
      value={String(value)}
      onChange={(e) => {
        const picked = options.find((o) => String(o.value) === e.target.value);
        if (picked) onChange(picked.value);
      }}
      className={cx(
        "h-7 rounded-md border border-line bg-panel px-2 text-[12px] text-text outline-none hover:bg-hover focus:border-faint",
        className,
      )}
    >
      {options.map((o) => (
        <option key={String(o.value)} value={String(o.value)} disabled={o.disabled}>
          {typeof o.label === "string" ? o.label : String(o.value)}
        </option>
      ))}
    </select>
  );
}

export const DEVICE_OPTIONS: Option<Device>[] = [
  { value: "auto", label: "Auto", title: "Le GPU s'il aide, sinon le CPU" },
  { value: "gpu", label: "GPU", title: "Un maximum de couches sur la carte graphique, le reste sur le CPU" },
  { value: "cpu", label: "CPU", title: "Le processeur et la RAM seulement, même avec un GPU" },
];

export const DEVICE_HELP: Record<Device, string> = {
  auto: "Auto : le GPU est utilisé quand il aide, sinon le CPU prend le relais.",
  gpu: "GPU : un maximum de couches sur la carte graphique ; ce qui ne tient pas passe sur le CPU.",
  cpu: "CPU : uniquement le processeur et la RAM, même si un GPU est présent.",
};

export const DEVICE_LABEL: Record<Device, string> = { auto: "Auto", gpu: "GPU", cpu: "CPU" };

const FIT_STYLE: Record<Verdict, string> = {
  gpu: "border-emerald-500/30 bg-emerald-500/10 text-emerald-300",
  hybrid: "border-amber-500/30 bg-amber-500/10 text-amber-300",
  cpu: "border-sky-500/30 bg-sky-500/10 text-sky-300",
  noGpu: "border-red-500/30 bg-red-500/10 text-red-300",
  tooBig: "border-red-500/30 bg-red-500/10 text-red-300",
};

export function fitLabel(fit: Fit): string {
  switch (fit.verdict) {
    case "gpu":
      return "Tient sur le GPU";
    case "hybrid":
      return `GPU + CPU · ${percent(fit.gpuShare)} GPU`;
    case "cpu":
      return "CPU uniquement";
    case "noGpu":
      return "Pas de GPU utilisable";
    case "tooBig":
      return "Trop gros pour cette machine";
  }
}

/** The memory arithmetic behind a verdict, for tooltips. */
export function fitExplanation(fit: Fit): string {
  const lines = [
    `Mémoire nécessaire ≈ ${bytes(fit.needed)} : poids ${bytes(fit.weights)} + cache KV ${bytes(fit.kvCache)} + marge.`,
    `Utilisable ici : GPU ${bytes(fit.usableGpu)} · RAM ${bytes(fit.usableRam)}.`,
  ];
  if (fit.gpuLayers !== null && fit.verdict !== "cpu") lines.push(`${fit.gpuLayers} couches sur le GPU.`);
  return lines.join("\n");
}

export function FitBadge({ fit, className }: { fit: Fit | null; className?: string }) {
  if (!fit) {
    return (
      <span className={cx("inline-flex h-5 items-center rounded-full border border-line px-2 text-[11px] text-faint", className)}>
        Compatibilité inconnue
      </span>
    );
  }
  return (
    <span
      title={fitExplanation(fit)}
      className={cx(
        "inline-flex h-5 shrink-0 items-center rounded-full border px-2 text-[11px] whitespace-nowrap",
        FIT_STYLE[fit.verdict],
        className,
      )}
    >
      {fitLabel(fit)}
    </span>
  );
}

/** Thin bar, or a spinner when the total is unknown. */
export function ProgressBar({ progress }: { progress: Progress | null }) {
  const total = progress?.total ?? null;
  if (!progress || total === null || total <= 0) {
    return (
      <div className="relative h-1 overflow-hidden rounded-full bg-line">
        <div className="absolute inset-y-0 w-1/3 animate-[lampix-slide_1.2s_ease-in-out_infinite] rounded-full bg-accent/70" />
      </div>
    );
  }
  const share = Math.min(1, progress.done / total);
  return (
    <div className="h-1 overflow-hidden rounded-full bg-line">
      <div className="h-full rounded-full bg-accent transition-[width] duration-300" style={{ width: `${share * 100}%` }} />
    </div>
  );
}

/** "1,2 / 4,5 Go · 27 %", or nothing measurable. */
export function progressText(progress: Progress | null): string | null {
  if (!progress?.total) return null;
  return `${bytesPair(progress.done, progress.total)} · ${percent(Math.min(1, progress.done / progress.total))}`;
}

export function Pill({ children, className, title }: { children: ReactNode; className?: string; title?: string }) {
  return (
    <span
      title={title}
      className={cx(
        "inline-flex h-5 shrink-0 items-center gap-1 rounded-full border border-line px-2 text-[11px] text-muted",
        className,
      )}
    >
      {children}
    </span>
  );
}

export function EmptyState({
  icon,
  title,
  children,
  action,
}: {
  icon: ReactNode;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
}) {
  return (
    <div className="mx-auto flex max-w-md flex-col items-center px-6 py-14 text-center">
      <span className="text-faint">{icon}</span>
      <p className="mt-3 font-medium text-text">{title}</p>
      {children && <div className="selectable mt-1.5 text-[12.5px] leading-relaxed break-words text-muted">{children}</div>}
      {action && <div className="mt-4">{action}</div>}
    </div>
  );
}

export function Spinner({ size = 14, className }: { size?: number; className?: string }) {
  return <LoaderCircle size={size} className={cx("animate-spin text-muted", className)} />;
}
