import { Cpu, MemoryStick, Microchip, RefreshCw } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { bytes, shortCpu, shortGpu } from "../lib/format";
import { useHub } from "../lib/hub";
import type { Gpu } from "../lib/types";
import { Slotted, Spinner } from "./controls";
import { IconButton } from "./ui";

/** This machine at a glance (CPU, RAM, main GPU); click for every GPU and the usable memory. */
export function HardwareChip() {
  const { t } = useT();
  const info = useHub((s) => s.hardware);
  const loading = useHub((s) => s.hardwareLoading);
  const error = useHub((s) => s.hardwareError);
  const loadHardware = useHub((s) => s.loadHardware);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    void loadHardware();
  }, [loadHardware]);

  // Opens on click and stays open until a click elsewhere or Escape: a hover panel
  // closed as soon as the pointer crossed the gap between the chip and the panel.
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

  if (!info) {
    return (
      <div className="flex items-center gap-2 text-[12px] text-faint">
        {loading ? <Spinner size={13} /> : <Cpu size={13} />}
        <span className="max-w-72 truncate" title={error ?? undefined}>
          {loading ? t("hardware.detecting") : error ? t("hardware.notDetected") : ""}
        </span>
        {error && (
          <IconButton className="size-6" title={t("common.retry")} onClick={() => void loadHardware(true)}>
            <RefreshCw size={12} />
          </IconButton>
        )}
      </div>
    );
  }

  const { hardware, mainGpu, usableGpu, usableRam } = info;
  const mainIndex = hardware.gpus.findIndex(
    (g) => g.name === mainGpu?.name && g.memoryTotal === mainGpu.memoryTotal,
  );

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        aria-expanded={open}
        aria-haspopup="dialog"
        onClick={() => setOpen((value) => !value)}
        className="flex h-7 items-center gap-2.5 rounded-full border border-line bg-panel px-3 text-[11.5px] text-muted hover:text-text"
      >
        <span className="flex items-center gap-1.5">
          <Cpu size={12} />
          {shortCpu(hardware.cpu.name)}
        </span>
        <span className="text-faint">·</span>
        <span className="flex items-center gap-1.5">
          <MemoryStick size={12} />
          {bytes(hardware.ramTotal)}
        </span>
        <span className="text-faint">·</span>
        <span className="flex items-center gap-1.5">
          <Microchip size={12} />
          {mainGpu ? `${shortGpu(mainGpu.name)} · ${bytes(mainGpu.memoryTotal)}` : t("hardware.noGpu")}
        </span>
      </button>

      {open && (
        <div role="dialog" className="absolute top-full right-0 z-30 mt-2 w-80 rounded-xl border border-line bg-elev p-3 text-[12px] shadow-2xl shadow-shade">
          <div className="flex items-center text-[11px] text-faint">
            {t("hardware.detected")}
            <IconButton
              className="ml-auto size-6"
              title={t("hardware.detectAgain")}
              onClick={() => void loadHardware(true)}
            >
              <RefreshCw size={12} className={loading ? "animate-spin" : undefined} />
            </IconButton>
          </div>
          <dl className="mt-1 space-y-1.5">
            <Line label={t("hardware.cpu")}>
              {hardware.cpu.name}
              <span className="block text-[11px] text-faint">
                {t("hardware.coresThreads", { cores: hardware.cpu.cores, threads: hardware.cpu.threads })}
                {hardware.cpu.avx512 ? " · AVX-512" : hardware.cpu.avx2 ? " · AVX2" : ""}
              </span>
            </Line>
            <Line label={t("hardware.ram")}>
              {bytes(hardware.ramTotal)}
              <span className="block text-[11px] text-faint">{t("hardware.free", { size: bytes(hardware.ramAvailable) })}</span>
            </Line>
            {hardware.gpus.length === 0 && <Line label="GPU">{t("hardware.noGpuDetected")}</Line>}
            {hardware.gpus.map((gpu, i) => (
              <Line key={`${gpu.name}-${i}`} label={hardware.gpus.length > 1 ? `GPU ${i + 1}` : "GPU"}>
                <GpuLine gpu={gpu} main={i === mainIndex} />
              </Line>
            ))}
          </dl>
          <div className="mt-3 rounded-lg bg-bg px-2.5 py-2 text-[11.5px] leading-relaxed text-muted">
            <Slotted
              text={t("hardware.usable")}
              slots={{
                vram: <span className="text-text">{bytes(usableGpu)}</span>,
                ram: <span className="text-text">{bytes(usableRam)}</span>,
              }}
            />
          </div>
          <p className="mt-2 text-[11px] text-faint">
            {hardware.os} · {hardware.arch}
          </p>
        </div>
      )}
    </div>
  );
}

function GpuLine({ gpu, main }: { gpu: Gpu; main: boolean }) {
  const { t } = useT();
  const details = [
    gpu.unified ? t("hardware.shared", { size: bytes(gpu.memoryTotal) }) : bytes(gpu.memoryTotal),
    gpu.memoryFree !== null && !gpu.unified ? t("hardware.free", { size: bytes(gpu.memoryFree) }) : null,
    gpu.integrated ? t("hardware.integrated") : null,
    gpu.driver ? t("hardware.driver", { version: gpu.driver }) : null,
  ].filter(Boolean);
  return (
    <>
      {gpu.name}
      {main && <span className="ml-1.5 text-[10.5px] text-accent">{t("hardware.main")}</span>}
      <span className="block text-[11px] text-faint">{details.join(" · ")}</span>
    </>
  );
}

function Line({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex gap-3">
      <dt className="w-20 shrink-0 text-faint">{label}</dt>
      <dd className="min-w-0 text-text">{children}</dd>
    </div>
  );
}
