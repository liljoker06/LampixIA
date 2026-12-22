import { Download, ImagePlus, RefreshCw, Server, TriangleAlert, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { useT } from "../i18n";
import { api } from "../lib/api";
import { useDraft } from "../lib/draft";
import { modelSubject, runningFor, useEngines } from "../lib/engines";
import { bytes } from "../lib/format";
import { sameModel, useApp } from "../lib/store";
import type { ModelRef, Sight } from "../lib/types";
import { Button, Spinner } from "./controls";
import { TaskProgress } from "./Tasks";
import { IconButton } from "./ui";

/** Chooses pictures to join to the message; `draws`: for the model to change them. */
export function AttachButton({ draws }: { draws: boolean }) {
  const { t } = useT();
  const input = useRef<HTMLInputElement>(null);
  const title = t(draws ? "attach.addToChange" : "attach.add");
  return (
    <>
      <IconButton title={title} aria-label={title} onClick={() => input.current?.click()}>
        <ImagePlus size={15} />
      </IconButton>
      <input
        ref={input}
        type="file"
        accept="image/*"
        multiple
        hidden
        onChange={(event) => {
          void useDraft.getState().join([...(event.target.files ?? [])]);
          event.target.value = ""; // the same file can be chosen again
        }}
      />
    </>
  );
}

/** Pictures dropped anywhere on the window join the message; `true` while some are held over it. */
export function usePictureDrop(enabled: boolean): boolean {
  const [over, setOver] = useState(false);
  useEffect(() => {
    if (!enabled) return;
    const onOver = (event: DragEvent) => {
      if (!event.dataTransfer?.types.includes("Files")) return;
      event.preventDefault();
      setOver(true);
    };
    const onLeave = (event: DragEvent) => {
      if (event.relatedTarget === null) setOver(false); // out of the window
    };
    const onDrop = (event: DragEvent) => {
      setOver(false);
      const files = [...(event.dataTransfer?.files ?? [])];
      if (files.length === 0) return;
      event.preventDefault();
      void useDraft.getState().join(files);
    };
    window.addEventListener("dragover", onOver);
    window.addEventListener("dragleave", onLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragover", onOver);
      window.removeEventListener("dragleave", onLeave);
      window.removeEventListener("drop", onDrop);
      setOver(false);
    };
  }, [enabled]);
  return over;
}

/** The pictures about to be sent, above the text. */
export function DraftPictures() {
  const { t } = useT();
  const pictures = useDraft((s) => s.pictures);
  const reading = useDraft((s) => s.reading);
  const remove = useDraft((s) => s.remove);
  if (pictures.length + reading === 0) return null;
  return (
    <ul className="mb-2.5 flex flex-wrap gap-2">
      {pictures.map((picture) => (
        <li key={picture.id} className="relative">
          <img
            src={picture.url}
            alt={t("attach.joined")}
            className="size-16 rounded-lg border border-line bg-bg object-cover"
          />
          <button
            type="button"
            title={t("attach.remove")}
            aria-label={t("attach.remove")}
            onClick={() => remove(picture.id)}
            className="absolute -top-1.5 -right-1.5 flex size-5 items-center justify-center rounded-full border border-line bg-elev text-muted hover:text-text"
          >
            <X size={11} />
          </button>
        </li>
      ))}
      {Array.from({ length: reading }, (_, i) => (
        <li
          key={`reading-${i}`}
          title={t("attach.reading")}
          className="flex size-16 items-center justify-center rounded-lg border border-line bg-bg"
        >
          <Spinner size={14} />
        </li>
      ))}
    </ul>
  );
}

/** Whether the chosen model can do something with pictures; `null` until it is known, or when `wanted` is off. */
export function useSight(wanted: boolean): Sight | null {
  const model = useApp((s) => s.model);
  // Loading a model, or giving one its file, changes the answer.
  const server = useEngines((s) => s.server);
  const loading = useEngines((s) => s.loading !== null);
  const [known, setKnown] = useState<{ model: ModelRef; sight: Sight } | null>(null);

  useEffect(() => {
    if (!wanted || !model || loading) return;
    let current = true;
    void api
      .modelSight(model)
      .catch((): Sight => ({ state: "unknown" })) // sending the message tells
      .then((sight) => current && setKnown({ model, sight }));
    return () => {
      current = false;
    };
  }, [wanted, model, server, loading]);

  return wanted && known && sameModel(known.model, model) ? known.sight : null;
}

/** Whether a message with pictures has to wait for another model, or for this one to be ready. */
export const blocksPictures = (sight: Sight | null) =>
  !!sight && sight.state !== "sees" && sight.state !== "unknown";

/** Why the pictures can't be sent yet, and what to do about it; `draws`: the model would change them. */
export function SightNote({ sight, draws }: { sight: Sight | null; draws: boolean }) {
  const { t } = useT();
  const modelId = sight && "modelId" in sight ? sight.modelId : null;
  const model = useEngines((s) => s.local?.djinio.find((m) => m.id === modelId));
  const task = useEngines((s) => model && runningFor(s.tasks, modelSubject(model.repo, model.quant, "djinio")));
  const server = useEngines((s) => s.server);
  const busy = useEngines((s) => s.loading !== null);
  const setView = useApp((s) => s.setView);

  const unlisted = modelId !== null && !model;
  useEffect(() => {
    if (unlisted) void useEngines.getState().refreshLocal();
  }, [unlisted]);

  if (task) return <TaskProgress task={task} className="mb-2.5" />;
  switch (sight?.state) {
    case "blind":
      return <Note>{t(draws ? "attach.cannotChange" : "attach.blind")}</Note>;
    case "lacks":
      return (
        <Note
          action={
            <Button
              variant="primary"
              icon={<Download size={12} />}
              disabled={!model}
              onClick={() => model && void useEngines.getState().completeModel(model)}
            >
              {t("attach.download")}
            </Button>
          }
        >
          {t(draws ? "attach.lacksToChange" : "attach.lacks", { size: bytes(sight.size) })}
        </Note>
      );
    case "reload":
      return (
        <Note
          action={
            <Button
              variant="primary"
              icon={<RefreshCw size={12} />}
              busy={busy}
              disabled={!server}
              onClick={() => server && void useEngines.getState().load(sight.modelId, server.device, server.context)}
            >
              {t("attach.reloadButton")}
            </Button>
          }
        >
          {t(draws ? "attach.reloadToChange" : "attach.reload")}
        </Note>
      );
    case "failed":
      return (
        <Note
          action={
            <Button icon={<Server size={12} />} onClick={() => setView("runtimes")}>
              {t("model.runtimesLink")}
            </Button>
          }
        >
          {t(draws ? "attach.failedToChange" : "attach.failed")}
        </Note>
      );
    default:
      return null;
  }
}

export function Note({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div role="status" className="mb-2.5 flex items-center gap-2 text-[12px] leading-relaxed text-amber-300/90">
      <TriangleAlert size={13} className="shrink-0" />
      <p className="min-w-0 flex-1">{children}</p>
      {action}
    </div>
  );
}
