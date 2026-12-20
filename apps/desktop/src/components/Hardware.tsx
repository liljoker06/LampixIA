import { Cpu, MemoryStick, Microchip, RefreshCw } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { bytes, shortCpu, shortGpu } from "../lib/format";
import { useHub } from "../lib/hub";
import type { Gpu } from "../lib/types";
import { Spinner } from "./controls";
import { IconButton } from "./ui";

/** This machine at a glance (CPU, RAM, main GPU); hover for every GPU and the usable memory. */
export function HardwareChip() {
  const info = useHub((s) => s.hardware);
  const loading = useHub((s) => s.hardwareLoading);
  const error = useHub((s) => s.hardwareError);
  const loadHardware = useHub((s) => s.loadHardware);
  const [open, setOpen] = useState(false);

  useEffect(() => {
    void loadHardware();
  }, [loadHardware]);

  if (!info) {
    return (
      <div className="flex items-center gap-2 text-[12px] text-faint">
        {loading ? <Spinner size={13} /> : <Cpu size={13} />}
        <span className="max-w-72 truncate" title={error ?? undefined}>
          {loading ? "Détection du matériel…" : error ? "Matériel non détecté" : ""}
        </span>
        {error && (
          <IconButton className="size-6" title="Réessayer" onClick={() => void loadHardware(true)}>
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
    <div
      className="relative"
      onMouseEnter={() => setOpen(true)}
      onMouseLeave={() => setOpen(false)}
      onFocus={() => setOpen(true)}
      onBlur={() => setOpen(false)}
    >
      <button
        type="button"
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
          {mainGpu ? `${shortGpu(mainGpu.name)} · ${bytes(mainGpu.memoryTotal)}` : "Pas de GPU"}
        </span>
      </button>

      {open && (
        <div className="absolute top-full right-0 z-30 mt-2 w-80 rounded-xl border border-line bg-elev p-3 text-[12px] shadow-2xl shadow-black/60">
          <div className="flex items-center text-[11px] text-faint">
            Matériel détecté
            <IconButton
              className="ml-auto size-6"
              title="Détecter à nouveau"
              onClick={() => void loadHardware(true)}
            >
              <RefreshCw size={12} className={loading ? "animate-spin" : undefined} />
            </IconButton>
          </div>
          <dl className="mt-1 space-y-1.5">
            <Line label="Processeur">
              {hardware.cpu.name}
              <span className="block text-[11px] text-faint">
                {hardware.cpu.cores} cœurs · {hardware.cpu.threads} threads
                {hardware.cpu.avx512 ? " · AVX-512" : hardware.cpu.avx2 ? " · AVX2" : ""}
              </span>
            </Line>
            <Line label="Mémoire vive">
              {bytes(hardware.ramTotal)}
              <span className="block text-[11px] text-faint">{bytes(hardware.ramAvailable)} libres</span>
            </Line>
            {hardware.gpus.length === 0 && <Line label="GPU">Aucun GPU détecté</Line>}
            {hardware.gpus.map((gpu, i) => (
              <Line key={`${gpu.name}-${i}`} label={hardware.gpus.length > 1 ? `GPU ${i + 1}` : "GPU"}>
                <GpuLine gpu={gpu} main={i === mainIndex} />
              </Line>
            ))}
          </dl>
          <div className="mt-3 rounded-lg bg-bg px-2.5 py-2 text-[11.5px] leading-relaxed text-muted">
            Utilisable par un modèle : <span className="text-text">{bytes(usableGpu)}</span> de VRAM et{" "}
            <span className="text-text">{bytes(usableRam)}</span> de RAM.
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
  const details = [
    gpu.unified ? `${bytes(gpu.memoryTotal)} partagés` : bytes(gpu.memoryTotal),
    gpu.memoryFree !== null && !gpu.unified ? `${bytes(gpu.memoryFree)} libres` : null,
    gpu.integrated ? "intégré" : null,
    gpu.driver ? `pilote ${gpu.driver}` : null,
  ].filter(Boolean);
  return (
    <>
      {gpu.name}
      {main && <span className="ml-1.5 text-[10.5px] text-accent">principal</span>}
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
