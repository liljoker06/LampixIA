import { ask, open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, HardDrive, Trash2, TriangleAlert } from "lucide-react";
import { useEffect } from "react";
import { i18n, useT } from "../i18n";
import { useEngines } from "../lib/engines";
import { ago, bytes, errorText } from "../lib/format";
import { useApp } from "../lib/store";
import { type DiskSpace, MOVE_SUBJECT, onDrive, type StorageInfo, useStorage } from "../lib/storage";
import { Button, Pill, Spinner } from "./controls";
import { cx } from "./ui";

/** A drive is short of room below this: Windows itself struggles under a few GB. */
const LOW_BYTES = 10 * 2 ** 30;

/** Whether the move of the models is running, from the tasks the backend reports. */
function useMoving(): boolean {
  return useEngines((s) => s.tasks.some((t) => t.subject === MOVE_SUBJECT && t.state === "running"));
}

/**
 * Settings → Storage: the drive the models are on, the room left on each drive, moving
 * the models to another one, and the downloads left unfinished.
 */
export function StorageSection() {
  const { t } = useT();
  const info = useStorage((s) => s.info);
  const loadError = useStorage((s) => s.loadError);
  const moving = useMoving();

  useEffect(() => {
    void useStorage.getState().load();
  }, []);

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <HardDrive size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">{t("storage.title")}</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">{t("storage.intro")}</p>
        </div>
      </div>

      <div className="space-y-4 px-4 py-4">
        {!info && !loadError && <Spinner />}
        {loadError && !info && (
          <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
            <TriangleAlert size={13} className="mt-0.5 shrink-0" />
            {t("storage.loadError", { error: loadError })}
          </p>
        )}
        {info && (
          <>
            <ModelsFolder info={info} />
            <DriveChoice info={info} moving={moving || info.moving} />
            <UnfinishedList info={info} />
            <p className="text-[11.5px] leading-relaxed text-faint">
              {t("storage.reserve", { reserve: bytes(info.reserve) })}
            </p>
          </>
        )}
      </div>
    </section>
  );
}

function ModelsFolder({ info }: { info: StorageInfo }) {
  const { t } = useT();
  const low = info.drive !== null && info.drive.available < LOW_BYTES;
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <p className="text-[12.5px] text-text">{t("storage.folder")}</p>
        {info.isDefault && <Pill>{t("storage.defaultFolder")}</Pill>}
        <span className="ml-auto text-[11.5px] text-muted">{t("storage.used", { size: bytes(info.modelsSize) })}</span>
      </div>
      <p className="selectable break-all rounded-md border border-line bg-elev px-2.5 py-1.5 font-mono text-[11.5px] text-muted">
        {info.modelsDir}
      </p>
      {!info.connected ? (
        <p className="flex items-start gap-1.5 text-[12px] leading-relaxed text-amber-300/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {t("storage.disconnected")}
        </p>
      ) : info.drive ? (
        <SpaceBar space={info.drive} />
      ) : (
        <p className="text-[11.5px] text-faint">{t("storage.driveUnknown")}</p>
      )}
      {low && info.drive && (
        <p className="flex items-start gap-1.5 text-[12px] leading-relaxed text-amber-300/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {t("storage.low", { drive: info.drive.mount })}
        </p>
      )}
    </div>
  );
}

/** How full a drive is, and what it has free. */
export function SpaceBar({ space }: { space: DiskSpace }) {
  const { t } = useT();
  const used = space.total > 0 ? Math.min(1, (space.total - space.available) / space.total) : 0;
  const low = space.available < LOW_BYTES;
  return (
    <div className="space-y-1">
      <div className="h-1.5 overflow-hidden rounded-full bg-elev">
        <div
          className={cx("h-full rounded-full", low ? "bg-red-400/80" : "bg-accent/70")}
          style={{ width: `${Math.round(used * 100)}%` }}
        />
      </div>
      <p className={cx("text-[11.5px]", low ? "text-red-300/90" : "text-faint")}>
        {t("storage.free", { free: bytes(space.available), total: bytes(space.total) })}
      </p>
    </div>
  );
}

/**
 * Asks, then starts moving the models to `to`. `true` once the move started. `picked`: a folder
 * chosen by hand, where the models may get a folder of their own (the backend decides).
 */
export async function moveModels(info: StorageInfo, to: string, picked = false): Promise<boolean> {
  const { t } = i18n();
  const empty = info.modelsSize === 0 && info.unfinished.length === 0;
  const body = !info.connected
    ? t("storage.moveDisconnectedBody", { to, from: info.modelsDir })
    : empty
      ? t("storage.moveEmptyBody", { to })
      : t("storage.moveBody", { size: bytes(info.modelsSize), to });
  const yes = await ask(
    picked ? `${body}\n\n${t("storage.pickedHint")}` : body,
    { title: t("storage.moveTitle"), kind: "info", okLabel: t("storage.moveAction"), cancelLabel: t("common.cancel") },
  );
  if (!yes) return false;
  try {
    await useStorage.getState().move(to);
    if (!empty) useApp.getState().inform(t("storage.moving"));
    return true;
  } catch (error) {
    useApp.getState().notify(t("storage.moveRefused", { error: errorText(error) }));
    return false;
  }
}

function DriveChoice({ info, moving }: { info: StorageInfo; moving: boolean }) {
  const { t } = useT();

  async function pickFolder() {
    const path = await open({ directory: true, title: t("storage.pickTitle") });
    if (typeof path === "string") await moveModels(info, path, true);
  }

  return (
    <div className="space-y-2">
      <div className="flex items-center gap-2">
        <p className="text-[12.5px] text-text">{t("storage.drives")}</p>
        {moving && <Spinner size={12} />}
      </div>
      <ul className="divide-y divide-line rounded-lg border border-line">
        {info.drives.map((drive) => {
          const current = info.drive ? drive.mount === info.drive.mount : onDrive(info.modelsDir, drive);
          return (
            <li key={drive.mount} className="flex items-center gap-3 px-3 py-2">
              <HardDrive size={14} className="shrink-0 text-muted" />
              <div className="min-w-0 flex-1">
                <p className="font-mono text-[12px] text-text">{drive.mount}</p>
                <SpaceBar space={drive} />
              </div>
              {current ? (
                <Pill>{t("storage.current")}</Pill>
              ) : (
                <Button disabled={moving} onClick={() => void moveModels(info, drive.suggested)} title={drive.suggested}>
                  {t("storage.useDrive")}
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      <Button icon={<FolderOpen size={12} />} disabled={moving} onClick={() => void pickFolder()}>
        {t("storage.otherFolder")}
      </Button>
    </div>
  );
}

function UnfinishedList({ info }: { info: StorageInfo }) {
  const { t } = useT();
  if (info.unfinished.length === 0) return null;

  async function remove(id: string, size: number) {
    const yes = await ask(t("storage.deleteBody", { id, size: bytes(size) }), {
      title: t("storage.deleteTitle"),
      kind: "warning",
      okLabel: t("common.delete"),
      cancelLabel: t("common.cancel"),
    });
    if (!yes) return;
    try {
      await useStorage.getState().deleteUnfinished(id);
      useApp.getState().inform(t("storage.deleted", { size: bytes(size) }));
    } catch (error) {
      useApp.getState().notify(error);
    }
  }

  return (
    <div className="space-y-2">
      <div>
        <p className="text-[12.5px] text-text">{t("storage.unfinishedTitle")}</p>
        <p className="mt-0.5 text-[11.5px] leading-relaxed text-muted">{t("storage.unfinishedHint")}</p>
      </div>
      <ul className="divide-y divide-line rounded-lg border border-line">
        {info.unfinished.map((entry) => (
          <li key={entry.id} className="flex items-center gap-3 px-3 py-2">
            <div className="min-w-0 flex-1">
              <p className="selectable truncate font-mono text-[11.5px] text-text" title={entry.id}>
                {entry.id}
              </p>
              <p className="text-[11px] text-faint">
                {bytes(entry.size)} · {ago(entry.modifiedAt)}
              </p>
            </div>
            {entry.downloading ? (
              <Pill>{t("storage.downloading")}</Pill>
            ) : (
              <Button variant="danger" icon={<Trash2 size={12} />} onClick={() => void remove(entry.id, entry.size)}>
                {t("storage.deleteUnfinished")}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
