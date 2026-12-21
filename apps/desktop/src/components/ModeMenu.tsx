import { Check, CheckCheck, ClipboardList, Hand, type LucideIcon, LockOpen, Play, WandSparkles } from "lucide-react";
import { type KeyboardEvent, useEffect, useRef, useState } from "react";
import { type Key, useT } from "../i18n";
import { useFiles } from "../lib/files";
import { EFFORTS, MODES, useMode } from "../lib/mode";
import { nextMode, useApp, useShownMode } from "../lib/store";
import type { Effort, Mode } from "../lib/types";
import { useWeb } from "../lib/web";
import { Button } from "./controls";
import { cx } from "./ui";

const ICONS: Record<Mode, LucideIcon> = {
  manual: Hand,
  acceptEdits: CheckCheck,
  plan: ClipboardList,
  auto: WandSparkles,
  fullAccess: LockOpen,
};
export const MODE_NAMES: Record<Mode, Key> = {
  manual: "mode.manual",
  acceptEdits: "mode.acceptEdits",
  plan: "mode.plan",
  auto: "mode.auto",
  fullAccess: "mode.fullAccess",
};
export const MODE_HINTS: Record<Mode, Key> = {
  manual: "mode.manualHint",
  acceptEdits: "mode.acceptEditsHint",
  plan: "mode.planHint",
  auto: "mode.autoHint",
  fullAccess: "mode.fullAccessHint",
};
/** Full access stands out: nobody should forget it is on. */
const tint = (mode: Mode) => (mode === "fullAccess" ? "text-red-300" : "text-accent");
export const EFFORT_NAMES: Record<Effort, Key> = {
  off: "mode.off",
  low: "mode.low",
  medium: "mode.medium",
  high: "mode.high",
};

/** What the model may do without asking, how hard it thinks and whether it may split the work, for the messages sent (remembered). */
export function ModeMenu({ hasProject }: { hasProject: boolean }) {
  const { t } = useT();
  const mode = useShownMode();
  const effort = useMode((s) => s.effort);
  const confirming = useMode((s) => s.confirming);
  const files = useFiles((s) => s.enabled);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  // Without files to change, only the effort counts.
  const usable = hasProject && files;
  const Icon = ICONS[mode];

  // Like the other panels of the message box: open until a click elsewhere or Escape.
  useEffect(() => {
    if (!open) return;
    list.current?.querySelector<HTMLElement>("[aria-checked=true]:not(:disabled)")?.focus();
    const onPointerDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape") setOpen(false);
    };
    document.addEventListener("pointerdown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
      useMode.getState().confirmFullAccess(false); // closed without an answer
    };
  }, [open]);

  function onKeyDown(event: KeyboardEvent) {
    if (event.key === "Tab" && event.shiftKey && usable) {
      event.preventDefault();
      nextMode();
      return;
    }
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    const items = [...(list.current?.querySelectorAll<HTMLElement>("[role=menuitemradio]") ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return; // on the slider, where the arrows set the effort
    event.preventDefault();
    items[(at + (event.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus();
  }

  return (
    <div ref={root} className="shrink-0 @2xl:relative">
      <button
        type="button"
        aria-expanded={open}
        aria-haspopup="menu"
        title={t("mode.button")}
        onClick={() => setOpen((value) => !value)}
        className={cx(
          "flex items-center gap-1.5 rounded-md px-2 py-1 text-[12px] transition-colors hover:bg-hover",
          usable && mode !== "manual" ? tint(mode) : "text-muted hover:text-text",
        )}
      >
        {usable && <Icon size={13} className="shrink-0" />}
        <span aria-live="polite" className={cx("whitespace-nowrap", usable && "hidden @lg:inline")}>
          {t(usable ? MODE_NAMES[mode] : "mode.effort")}
        </span>
        <Bars effort={effort} />
      </button>

      {open && (
        <div
          onKeyDown={onKeyDown}
          className="absolute right-0 bottom-full z-30 mb-2 max-h-[calc(100vh-5rem)] w-88 max-w-full overflow-y-auto rounded-xl border border-line bg-elev p-1.5 text-[12px] shadow-2xl shadow-shade @2xl:max-w-none"
        >
          <div className="flex items-center gap-1.5 px-2 pt-1 pb-1.5 text-[11px] text-faint">
            <span className="mr-auto">{t("mode.title")}</span>
            {usable && (
              <>
                <Kbd>{t("mode.shift")}</Kbd>
                <Kbd>Tab</Kbd>
                <span>{t("mode.keys")}</span>
              </>
            )}
          </div>
          <div ref={list} role="menu" aria-label={t("mode.title")}>
            {MODES.map((value) => {
              const ModeIcon = ICONS[value];
              const chosen = value === mode;
              return (
                <button
                  key={value}
                  type="button"
                  role="menuitemradio"
                  aria-checked={chosen}
                  disabled={!usable}
                  onClick={() => {
                    useMode.getState().setMode(value);
                    if (!useMode.getState().confirming) setOpen(false);
                  }}
                  className={cx(
                    "flex w-full items-start gap-2.5 rounded-lg px-2 py-1.5 text-left outline-none hover:bg-hover focus-visible:bg-hover disabled:pointer-events-none disabled:opacity-45",
                    chosen && usable && "bg-hover",
                  )}
                >
                  <ModeIcon size={14} className={cx("mt-0.5 shrink-0", chosen && usable ? tint(value) : "text-muted")} />
                  <span className="min-w-0 flex-1">
                    <span className="block text-[12.5px] text-text">{t(MODE_NAMES[value])}</span>
                    <span className="block text-[11.5px] leading-snug text-muted">{t(MODE_HINTS[value])}</span>
                  </span>
                  {chosen && usable && <Check size={14} className={cx("mt-0.5 shrink-0", tint(value))} />}
                </button>
              );
            })}
          </div>
          {confirming && (
            <div className="px-2 pt-1.5 pb-1">
              <FullAccessWarning onAnswer={() => setOpen(false)} />
            </div>
          )}
          {!usable && (
            <p className="px-2 pt-1 pb-1.5 text-[11.5px] leading-relaxed text-muted">
              {t(hasProject ? "mode.needsFiles" : "mode.needsProject")}
            </p>
          )}
          <div className="mx-2 mt-1.5 border-t border-line pt-2.5 pb-1.5">
            <EffortSlider />
          </div>
          <div className="mx-2 mt-1.5 border-t border-line pt-2.5 pb-1.5">
            <AgentsSwitch hasFiles={usable} />
          </div>
        </div>
      )}
    </div>
  );
}

/** Before the first use of Full access: what it opens, and the user's yes. */
export function FullAccessWarning({ onAnswer }: { onAnswer?: () => void }) {
  const { t } = useT();
  const box = useRef<HTMLDivElement>(null);
  const answer = (yes: boolean) => {
    useMode.getState().confirmFullAccess(yes);
    if (yes) onAnswer?.();
  };

  useEffect(() => {
    box.current?.scrollIntoView({ block: "nearest" });
  }, []);

  return (
    <div ref={box} role="alert" className="rounded-lg border border-red-500/40 bg-red-500/10 p-2.5 text-[12px]">
      <p className="flex items-center gap-1.5 font-medium text-text">
        <LockOpen size={13} className="shrink-0 text-red-300" />
        {t("mode.fullAccessAsk")}
      </p>
      <p className="mt-1 leading-relaxed text-muted">{t("mode.fullAccessWarning")}</p>
      <div className="mt-2 flex flex-wrap gap-1.5">
        <Button onClick={() => answer(true)}>
          {t("mode.fullAccessYes")}
        </Button>
        <Button variant="ghost" onClick={() => answer(false)}>
          {t("mode.fullAccessNo")}
        </Button>
      </div>
    </div>
  );
}

function Kbd({ children }: { children: string }) {
  return <kbd className="rounded border border-line bg-panel px-1 py-px font-sans text-[10px] text-muted">{children}</kbd>;
}

/** The level of effort at a glance: one bar for each. */
function Bars({ effort }: { effort: Effort }) {
  const level = EFFORTS.indexOf(effort);
  return (
    <span aria-hidden className="flex shrink-0 items-end gap-[2px]">
      {[1, 2, 3].map((bar) => (
        <span
          key={bar}
          className={cx("w-[2.5px] rounded-full", bar <= level ? "bg-accent" : "bg-text/20")}
          style={{ height: 3 + bar * 2.5 }}
        />
      ))}
    </span>
  );
}

/** How hard a reasoning model thinks before it answers, on four stops. */
export function EffortSlider() {
  const { t } = useT();
  const effort = useMode((s) => s.effort);
  const setEffort = useMode((s) => s.setEffort);
  const level = EFFORTS.indexOf(effort);
  const last = EFFORTS.length - 1;
  /** Where a stop sits: the handle (18px wide) stays inside the track. */
  const at = (stop: number) => `calc(12px + (100% - 24px) * ${stop / last})`;

  return (
    <div>
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[12.5px] text-text">{t("mode.effortLevel", { level: t(EFFORT_NAMES[effort]) })}</span>
        <span className="text-[11px] text-faint">{effort === "off" && t("mode.offHint")}</span>
      </div>
      <div className="relative mt-2 h-6 rounded-full border border-line bg-panel has-focus-visible:border-accent">
        <div
          aria-hidden
          className="absolute inset-y-0 left-0 rounded-full bg-accent/25 transition-[width] duration-150"
          style={{ width: `calc(${at(level)} + 11px)` }}
        />
        {EFFORTS.map((value, stop) => (
          <span
            key={value}
            aria-hidden
            className="absolute top-1/2 size-1 -translate-1/2 rounded-full bg-text/30"
            style={{ left: at(stop) }}
          />
        ))}
        <span
          aria-hidden
          className="absolute top-1/2 size-[18px] -translate-1/2 rounded-full bg-accent shadow-sm shadow-shade transition-[left] duration-150"
          style={{ left: at(level) }}
        />
        <input
          type="range"
          min={0}
          max={last}
          step={1}
          value={level}
          aria-label={t("mode.effort")}
          aria-valuetext={t(EFFORT_NAMES[effort])}
          onChange={(event) => setEffort(EFFORTS[Number(event.target.value)])}
          className="absolute inset-0 m-0 size-full cursor-pointer opacity-0"
        />
      </div>
      <div className="mt-1 flex justify-between text-[11px] text-faint">
        <span>{t("mode.faster")}</span>
        <span>{t("mode.smarter")}</span>
      </div>
      <p className="mt-1.5 text-[11.5px] leading-relaxed text-muted">{t("mode.effortHint")}</p>
    </div>
  );
}

/** Whether the model may split a task between sub-agents. */
function AgentsSwitch({ hasFiles }: { hasFiles: boolean }) {
  const { t } = useT();
  const web = useWeb((s) => s.enabled);
  const agents = useMode((s) => s.agents);
  const setAgents = useMode((s) => s.setAgents);
  // Without any tool, a sub-agent could do nothing more than the model itself: none is offered.
  const hint = t(web || hasFiles ? "mode.agentsHint" : "mode.agentsNeed");
  return (
    <button
      type="button"
      role="switch"
      aria-checked={agents}
      aria-label={t("mode.agents")}
      aria-description={hint}
      onClick={() => setAgents(!agents)}
      className="flex w-full items-center gap-3 text-left"
    >
      <span className="min-w-0 flex-1">
        <span className="block text-[12.5px] text-text">{t("mode.agents")}</span>
        <span className="mt-0.5 block text-[11.5px] leading-snug text-muted">{hint}</span>
      </span>
      <span
        className={cx("relative h-4 w-7 shrink-0 rounded-full transition-colors", agents ? "bg-accent" : "bg-text/20")}
      >
        <span
          className={cx(
            "absolute top-0.5 size-3 rounded-full transition-[left]",
            agents ? "left-3.5 bg-on-accent" : "left-0.5 bg-muted",
          )}
        />
      </span>
    </button>
  );
}

/** Under a plan: the user has it carried out, asking before each change or not (always before a command). */
export function PlanActions() {
  const { t } = useT();
  const send = useApp((s) => s.send);
  const [started, setStarted] = useState<Mode | null>(null);

  async function carryOut(next: Mode) {
    if (started) return;
    setStarted(next);
    const { mode, setMode } = useMode.getState();
    setMode(next);
    useFiles.getState().setEnabled(true); // carrying it out takes the files
    if (!(await send(t("mode.goAhead")))) {
      setMode(mode);
      setStarted(null);
    }
  }

  return (
    <div className="rounded-lg border border-accent/30 bg-accent/[0.04] p-2.5">
      <p className="flex items-start gap-1.5 text-[12.5px] text-text">
        <ClipboardList size={13} className="mt-0.5 shrink-0 text-accent" />
        {t("mode.planReady")}
      </p>
      <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
        <Button
          variant="primary"
          icon={<Play size={12} />}
          busy={started === "manual"}
          disabled={!!started}
          onClick={() => void carryOut("manual")}
        >
          {t("mode.carryOut")}
        </Button>
        <Button
          icon={<CheckCheck size={13} />}
          busy={started === "acceptEdits"}
          disabled={!!started}
          title={t("mode.acceptEditsHint")}
          onClick={() => void carryOut("acceptEdits")}
        >
          {t("mode.carryOutAll")}
        </Button>
      </div>
    </div>
  );
}
