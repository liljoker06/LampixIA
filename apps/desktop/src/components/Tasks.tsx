import { ChevronDown, ChevronRight, CircleAlert, CircleCheck, CircleStop, X } from "lucide-react";
import { useState } from "react";
import { useEngines } from "../lib/engines";
import { since } from "../lib/format";
import type { Task } from "../lib/types";
import { ProgressBar, Spinner, progressText } from "./controls";
import { IconButton, cx, useNow } from "./ui";

/** Progress of a running task, inline in a card or a table row. */
export function TaskProgress({ task, className }: { task: Task; className?: string }) {
  const cancel = useEngines((s) => s.cancel);
  const measured = progressText(task.progress);
  return (
    <div className={cx("min-w-0", className)}>
      <div className="flex items-center gap-2 text-[11px] text-muted">
        <span className="min-w-0 flex-1 truncate" title={task.progress?.message}>
          {task.progress?.message || "Préparation…"}
        </span>
        {measured && <span className="shrink-0 font-mono text-[10.5px] text-faint">{measured}</span>}
        <IconButton className="size-5" title="Annuler" onClick={() => void cancel(task.id)}>
          <X size={12} />
        </IconButton>
      </div>
      <div className="mt-1">
        <ProgressBar progress={task.progress} />
      </div>
    </div>
  );
}

/** Tasks tray at the bottom of the sidebar: running tasks, then the recent ones. */
export function TasksTray() {
  const tasks = useEngines((s) => s.tasks);
  const clearFinished = useEngines((s) => s.clearFinished);
  const [open, setOpen] = useState(true);
  const now = useNow(30_000);
  if (tasks.length === 0) return null;

  const running = tasks.filter((t) => t.state === "running").length;
  const finished = tasks.length - running;

  return (
    <div className="border-t border-line px-2 py-1.5">
      <div className="flex h-6 items-center gap-1 px-1 text-[11px] text-muted">
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          className="flex min-w-0 flex-1 items-center gap-1 rounded hover:text-text"
        >
          {open ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
          <span>Tâches</span>
          {running > 0 && <Spinner size={11} className="text-accent" />}
          <span className="ml-auto">{running > 0 ? `${running} en cours` : tasks.length}</span>
        </button>
        {finished > 0 && (
          <button type="button" onClick={clearFinished} className="shrink-0 rounded px-1 text-faint hover:text-text" title="Retirer les tâches terminées">
            Effacer
          </button>
        )}
      </div>
      {open && (
        <div className="max-h-56 space-y-1 overflow-y-auto pt-1">
          {tasks.map((task) => (
            <TaskRow key={task.id} task={task} now={now} />
          ))}
        </div>
      )}
    </div>
  );
}

function TaskRow({ task, now }: { task: Task; now: number }) {
  // Errors are clamped to two lines; a click shows the whole French explanation.
  const [expanded, setExpanded] = useState(false);
  if (task.state === "running") {
    return (
      <div className="rounded-lg bg-elev/60 px-2.5 py-2">
        <div className="truncate text-[12px] text-text" title={task.title}>
          {task.title}
        </div>
        <TaskProgress task={task} className="mt-1" />
      </div>
    );
  }

  const icon =
    task.state === "done" ? (
      <CircleCheck size={12} className="shrink-0 text-emerald-400/80" />
    ) : task.state === "error" ? (
      <CircleAlert size={12} className="shrink-0 text-red-400" />
    ) : (
      <CircleStop size={12} className="shrink-0 text-faint" />
    );
  const status = task.state === "done" ? "terminé" : task.state === "error" ? "échec" : "annulé";

  return (
    <div className="rounded-lg px-2.5 py-1.5" title={task.error ?? undefined}>
      <div className="flex items-center gap-1.5 text-[12px]">
        {icon}
        <span className="min-w-0 flex-1 truncate text-muted">{task.title}</span>
        <span className="shrink-0 text-[10.5px] text-faint">{since(task.finishedAt ?? task.startedAt, now)}</span>
      </div>
      {task.state === "error" ? (
        <p
          onClick={() => setExpanded((v) => !v)}
          title={expanded ? "Réduire" : "Afficher tout le message"}
          className={cx(
            "selectable mt-0.5 cursor-pointer pl-[18px] text-[11px] leading-snug break-words text-red-300/80",
            !expanded && "line-clamp-2",
          )}
        >
          {task.error ?? status}
        </p>
      ) : (
        task.state === "cancelled" && <p className="mt-0.5 pl-[18px] text-[11px] text-faint">Annulée</p>
      )}
    </div>
  );
}
