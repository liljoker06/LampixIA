import { SquareTerminal, X } from "lucide-react";
import { useState } from "react";
import { useT } from "../i18n";
import { useApp } from "../lib/store";
import type { AllowedCommand, Project } from "../lib/types";
import { CommandFolder } from "./CommandOutput";
import { Spinner } from "./controls";
import { IconButton, ProjectBadge } from "./ui";

/** Settings: the commands that run without asking, in each project, and how to have them ask again. */
export function CommandsSection() {
  const { t } = useT();
  const projects = useApp((s) => s.projects);
  const allowing = projects.filter((p) => p.allowedCommands?.length);

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <SquareTerminal size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("commands.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("commands.intro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        {allowing.length === 0 && <p className="text-[12px] leading-relaxed text-muted">{t("commands.none")}</p>}
        {allowing.map((project) => (
          <div key={project.id}>
            <p title={project.path} className="flex items-center gap-2 text-[12.5px] font-medium text-text">
              <ProjectBadge name={project.name} />
              <span className="truncate">{project.name}</span>
            </p>
            <ul className="mt-1.5 divide-y divide-line rounded-lg border border-line">
              {project.allowedCommands?.map((allowed) => (
                <Allowed key={`${allowed.folder ?? ""}\n${allowed.command}`} project={project} allowed={allowed} />
              ))}
            </ul>
          </div>
        ))}
      </div>
    </section>
  );
}

function Allowed({ project, allowed }: { project: Project; allowed: AllowedCommand }) {
  const { t } = useT();
  const forgetCommand = useApp((s) => s.forgetCommand);
  const [busy, setBusy] = useState(false);

  async function forget() {
    setBusy(true);
    await forgetCommand(project.id, allowed);
    setBusy(false); // still there when it was refused
  }

  return (
    <li className="flex items-start gap-2 py-1.5 pr-1.5 pl-2.5">
      <div className="min-w-0 flex-1 py-1">
        <p className="selectable font-mono text-[11.5px] leading-relaxed break-words whitespace-pre-wrap text-text">
          {allowed.command}
        </p>
        <div className="text-[11px] text-muted">
          {allowed.folder ? <CommandFolder path={allowed.folder} /> : t("commands.inRoot")}
        </div>
      </div>
      <IconButton
        title={t("commands.forget")}
        aria-label={`${t("commands.forget")}: ${allowed.command}`}
        disabled={busy}
        onClick={() => void forget()}
      >
        {busy ? <Spinner size={13} /> : <X size={14} />}
      </IconButton>
    </li>
  );
}
