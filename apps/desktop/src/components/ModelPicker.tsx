import { Check, ChevronDown, Cpu, Eye, Image, RefreshCw, WandSparkles, WrenchOff } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { capabilitiesOf, useKnowledge } from "../lib/knowledge";
import { makesPictures } from "../lib/picture";
import { sameModel, useApp } from "../lib/store";
import { trialOf, uselessOnFiles, useTrials } from "../lib/trials";
import type { ModelRef } from "../lib/types";
import { VerdictLabel } from "./Trial";
import { cx } from "./ui";

/** The endpoint of the built-in server while it holds a model that writes. */
const BUILT_IN = "djinio";

export function ModelPicker() {
  const endpoints = useApp((s) => s.endpoints);
  const model = useApp((s) => s.model);
  const setModel = useApp((s) => s.setModel);
  const discover = useApp((s) => s.discover);
  const discovering = useApp((s) => s.discovering);
  const capabilities = useKnowledge((s) => s.capabilities);
  const builtInSees = useEngines((s) => !!s.server?.sees);
  const trials = useTrials((s) => s.trials);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const { t, tn } = useT();

  useEffect(() => {
    if (!open) return;
    const onPointer = (e: MouseEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onPointer);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onPointer);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const online = endpoints.filter((e) => e.online);
  const offline = endpoints.filter((e) => !e.online);
  // Its test on this computer says more than the catalog; a model in neither gets no hint.
  // An image model has no use for tools.
  const noTools = (ref: ModelRef) => {
    const trial = trialOf(trials, ref);
    if (trial) return uselessOnFiles(trial.verdict);
    return !makesPictures(ref) && capabilitiesOf(capabilities, ref.model)?.tools === false;
  };
  // The built-in runtime knows for sure: the catalog doesn't say whether the file for it is there.
  const sees = (ref: ModelRef) =>
    ref.endpointId === BUILT_IN || makesPictures(ref)
      ? builtInSees
      : !!capabilitiesOf(capabilities, ref.model)?.vision;

  return (
    <div ref={root} className="relative min-w-0">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex max-w-full items-center gap-1.5 rounded-md px-2 py-1 text-[12px] text-muted hover:bg-hover hover:text-text"
      >
        {makesPictures(model) ? <Image size={13} className="shrink-0" /> : <Cpu size={13} className="shrink-0" />}
        <span className="max-w-52 min-w-0 truncate">{model?.model ?? t("chat.chooseModel")}</span>
        {model && noTools(model) && (
          <span title={t("hub.noToolsHint")} className="shrink-0 text-amber-300/70">
            <WrenchOff size={12} />
          </span>
        )}
        <ChevronDown size={12} className="shrink-0" />
      </button>

      {open && (
        <div className="absolute right-0 bottom-full z-20 mb-2 max-h-[420px] w-80 overflow-y-auto rounded-xl border border-line bg-elev p-1.5 shadow-2xl shadow-shade">
          {online.map((e) => (
            <div key={e.endpoint.id} className="pb-1">
              <div className="flex items-center gap-2 px-2 pt-1.5 pb-1 text-[11px] text-faint">
                <span className="size-1.5 rounded-full bg-emerald-400" />
                <span className="font-medium text-muted">{e.endpoint.name}</span>
                <span className="ml-auto">{tn("chat.models", e.models.length)}</span>
              </div>
              {e.models.length === 0 && (
                <p className="px-2 py-1 text-[12px] text-faint">{t("chat.noModelsInstalled")}</p>
              )}
              {e.models.map((name) => {
                const ref = { endpointId: e.endpoint.id, model: name };
                const selected = sameModel(ref, model);
                const verdict = trialOf(trials, ref)?.verdict;
                return (
                  <button
                    key={name}
                    type="button"
                    onClick={() => {
                      setModel(ref);
                      setOpen(false);
                    }}
                    className={cx(
                      "flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-[12.5px] hover:bg-hover",
                      selected && "text-text",
                    )}
                  >
                    {makesPictures(ref) && (
                      <span title={t("runtimes.picturesHint")} className="shrink-0 text-muted">
                        <Image size={13} />
                      </span>
                    )}
                    <span className="truncate">{name}</span>
                    {sees(ref) && (
                      <span title={t(makesPictures(ref) ? "attach.changes" : "attach.sees")} className="shrink-0 text-muted">
                        {makesPictures(ref) ? <WandSparkles size={13} /> : <Eye size={13} />}
                      </span>
                    )}
                    {verdict && <VerdictLabel verdict={verdict} />}
                    {!verdict && noTools(ref) && (
                      <span
                        title={t("hub.noToolsHint")}
                        className="shrink-0 rounded-full border border-amber-500/25 px-1.5 text-[10.5px] text-amber-300/80"
                      >
                        {t("hub.noTools")}
                      </span>
                    )}
                    {selected && <Check size={13} className="ml-auto shrink-0 text-accent" />}
                  </button>
                );
              })}
            </div>
          ))}

          {offline.length > 0 && (
            <p className="px-2 py-1.5 text-[11px] leading-relaxed text-faint">
              {t("chat.offline", { names: offline.map((e) => e.endpoint.name).join(", ") })}
            </p>
          )}

          <div className="mt-1 border-t border-line pt-1">
            <button
              type="button"
              onClick={() => void discover()}
              className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-[12px] text-muted hover:bg-hover hover:text-text"
            >
              <RefreshCw size={12} className={discovering ? "animate-spin" : undefined} />
              {t("chat.scanAgain")}
            </button>
          </div>
        </div>
      )}
    </div>
  );
}
