import { Check, ChevronDown, FlaskConical, FolderClosed, Lightbulb, MessageSquare, X } from "lucide-react";
import { useEffect } from "react";
import { type Key, useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { useFiles } from "../lib/files";
import { bytes, duration, since } from "../lib/format";
import { useHub } from "../lib/hub";
import { sameModel, useApp } from "../lib/store";
import { better, trialOf, uselessOnFiles, useTesting, useTrialTask, useTrials } from "../lib/trials";
import type { Trial, TrialCandidate, TrialMiss, TrialVerdict } from "../lib/types";
import { Note } from "./Attach";
import { Button } from "./controls";
import { TaskProgress } from "./Tasks";
import { cx, useNow } from "./ui";

const LOOK: Record<TrialVerdict, { label: Key; sentence: Key; tone: string }> = {
  works: { label: "trial.works", sentence: "trial.worksLong", tone: "border-emerald-500/30 text-emerald-300" },
  helps: { label: "trial.helps", sentence: "trial.helpsLong", tone: "border-accent/40 text-accent" },
  talks: { label: "trial.talks", sentence: "trial.talksLong", tone: "border-line-strong text-text" },
  tooSlow: { label: "trial.tooSlow", sentence: "trial.tooSlowLong", tone: "border-amber-500/30 text-amber-300" },
  fails: { label: "trial.fails", sentence: "trial.failsLong", tone: "border-red-500/30 text-red-300" },
};

const MISSES: Record<TrialMiss, Key> = {
  wrong: "trial.wrong",
  otherLanguage: "trial.otherLanguage",
  noTools: "trial.noTools",
  noCall: "trial.noCall",
  badCall: "trial.badCall",
  needlessCall: "trial.needlessCall",
  endless: "trial.endless",
  tooSlow: "trial.tooSlowStep",
  contextTooShort: "trial.contextTooShort",
  serverError: "trial.serverError",
};

/** What came out of the test, in a few words. */
export function VerdictLabel({ verdict, className }: { verdict: TrialVerdict; className?: string }) {
  const { t } = useT();
  const { label, sentence, tone } = LOOK[verdict];
  return (
    <span title={t(sentence)} className={cx("shrink-0 rounded-full border px-1.5 text-[10.5px]", tone, className)}>
      {t(label)}
    </span>
  );
}

/** The same, which opens the details. */
export function VerdictButton({ trial, open, onToggle }: { trial: Trial; open: boolean; onToggle: () => void }) {
  const { t } = useT();
  return (
    <button
      type="button"
      aria-expanded={open}
      title={t(open ? "trial.hide" : "trial.show")}
      onClick={onToggle}
      className={cx(
        "inline-flex h-5 shrink-0 items-center gap-1 rounded-full border px-2 text-[11px] hover:bg-hover",
        LOOK[trial.verdict].tone,
      )}
    >
      {t(LOOK[trial.verdict].label)}
      <ChevronDown size={11} className={cx("transition-transform", open && "rotate-180")} />
    </button>
  );
}

/** Starts the test of a model; hidden while it runs (its progress shows instead). */
export function TestButton({
  candidate,
  name,
  again = false,
  blocked = null,
}: {
  candidate: () => TrialCandidate;
  name: string;
  again?: boolean;
  /** Why it can't be tested now. */
  blocked?: string | null;
}) {
  const { t } = useT();
  const testing = useTesting();
  const why = blocked ?? (testing ? t("trial.busy") : null);
  return (
    <Button
      icon={<FlaskConical size={12} />}
      disabled={!!why}
      title={why ?? t("trial.testHint")}
      onClick={() => void useTrials.getState().start(candidate(), name)}
    >
      {t(again ? "trial.again" : "trial.test")}
    </Button>
  );
}

/** The test under way, or the details of the last one. */
export function TrialDetails({ candidate, trial, open }: { candidate: TrialCandidate; trial?: Trial; open: boolean }) {
  const task = useTrialTask(candidate);
  if (task) return <TaskProgress task={task} className="mt-2" />;
  return trial && open ? <Details trial={trial} /> : null;
}

function paceWord(pace: number): Key {
  if (pace >= 25) return "trial.paceFast";
  if (pace >= 8) return "trial.paceGood";
  return pace >= 3 ? "trial.paceSlow" : "trial.paceCrawl";
}

function Details({ trial }: { trial: Trial }) {
  const { t } = useT();
  const now = useNow(60_000);
  const setModel = useApp((s) => s.setModel);
  const setView = useApp((s) => s.setView);
  const served = useApp((s) =>
    s.endpoints.some((e) => e.online && e.endpoint.id === trial.model.endpointId && e.models.includes(trial.model.model)),
  );
  // Another model may be in the built-in server by now, under the same name.
  const elsewhere = useEngines((s) => trial.modelId !== null && s.server?.modelId !== trial.modelId);
  const chosen = useApp((s) => s.model !== null && sameModel(s.model, trial.model));

  const facts = [
    trial.pace !== null && t(paceWord(trial.pace)),
    trial.pace !== null && t("trial.pace", { pace: trial.pace >= 10 ? Math.round(trial.pace) : Math.round(trial.pace * 10) / 10 }),
    trial.waitMs !== null && t("trial.wait", { time: duration(trial.waitMs) }),
  ].filter(Boolean);

  return (
    <div className="mt-2 rounded-lg border border-line bg-bg p-3 text-[12px] leading-relaxed">
      <p className="text-text">{t(LOOK[trial.verdict].sentence)}</p>
      {facts.length > 0 && <p className="text-muted">{facts.join(" · ")}</p>}
      <ul className="mt-2 space-y-1">
        {trial.scores.map(({ exercise, miss }) => (
          <li key={exercise} className="flex items-start gap-2 text-muted">
            {miss === null ? (
              <Check size={13} className="mt-[3px] shrink-0 text-emerald-400" />
            ) : (
              <X size={13} className="mt-[3px] shrink-0 text-amber-300/90" />
            )}
            <span className="min-w-0">
              {t(`trial.${exercise}`)}
              {miss !== null && <span className="text-faint"> · {t(MISSES[miss])}</span>}
            </span>
          </li>
        ))}
      </ul>
      {trial.verdict !== "works" && <Suggestion trial={trial} />}
      <div className="mt-2.5 flex flex-wrap items-center gap-2">
        <p className="min-w-0 flex-1 text-[11px] text-faint">
          {t("trial.tested", { ago: since(trial.testedAt, now) })} · {t("trial.note")}
        </p>
        {served && !elsewhere && trial.verdict !== "fails" && (
          <Button
            variant={trial.verdict === "works" ? "primary" : "secondary"}
            icon={<MessageSquare size={12} />}
            onClick={() => {
              if (!chosen) setModel(trial.model);
              setView("threads");
            }}
          >
            {t("trial.use")}
          </Button>
        )}
      </div>
    </div>
  );
}

/** Another model that should do better here. */
function Suggestion({ trial }: { trial: Trial }) {
  const { t } = useT();
  const trials = useTrials((s) => s.trials);
  const catalog = useTrials((s) => s.catalog);
  const local = useEngines((s) => s.local);
  const setView = useApp((s) => s.setView);
  useEffect(() => void useTrials.getState().loadCatalog(), []);

  const other = better(trial, trials, catalog, local?.djinio ?? []);
  if (!other) return null;
  return (
    <div className="mt-2.5 flex items-center gap-2 rounded-md bg-elev/60 px-2.5 py-1.5">
      <Lightbulb size={13} className="shrink-0 text-accent" />
      <p className="min-w-0 flex-1 break-words">
        {other.kind === "installed"
          ? t("trial.betterInstalled", { name: other.name })
          : other.size === null
            ? t("trial.betterCatalog", { name: other.name })
            : t("trial.betterCatalogSize", { name: other.name, size: bytes(other.size) })}
      </p>
      {other.kind === "catalog" && (
        <Button
          onClick={() => {
            useHub.getState().open(other.repoId);
            setView("hub");
          }}
        >
          {t("trial.see")}
        </Button>
      )}
    </div>
  );
}

/** Above the message box: the files are on, and the test showed that this model can't work on them. */
export function FilesNote() {
  const { t } = useT();
  const model = useApp((s) => s.model);
  const enabled = useFiles((s) => s.enabled);
  const verdict = useTrials((s) => trialOf(s.trials, model)?.verdict);
  if (!enabled || !uselessOnFiles(verdict)) return null;
  return (
    <Note
      action={
        <Button icon={<FolderClosed size={12} />} onClick={() => useFiles.getState().setEnabled(false)}>
          {t("trial.filesOff")}
        </Button>
      }
    >
      {t("trial.filesNote")}
    </Note>
  );
}
