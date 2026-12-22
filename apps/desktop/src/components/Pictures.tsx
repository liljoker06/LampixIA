import { Check, ChevronLeft, ChevronRight, Copy, Download, ImageOff, ImagePlus, WandSparkles, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { type Translator, useT } from "../i18n";
import { useDraft } from "../lib/draft";
import { canCopyPictures, copyPicture, makesPictures, pictureUrl, savePicture } from "../lib/picture";
import { useApp } from "../lib/store";
import type { Attachment, DrawingProgress, Message } from "../lib/types";
import { ProgressBar, Spinner } from "./controls";
import { IconButton, cx } from "./ui";

/** Room between two pictures, in pixels. */
const GAP = 8;

/** A picture of a thread; one the user joined has no seed. */
type Shown = Attachment & { seed?: number };

/**
 * The pictures of an answer, in the shape that was asked for. While they are made, the ones to
 * come keep their place, and the one being made shows how it is going.
 */
export function Pictures({
  threadId,
  message,
  prompt,
  running,
}: {
  threadId: string;
  message: Message;
  /** The description they were made from. */
  prompt: string;
  running: boolean;
}) {
  const { t } = useT();
  const progress = useApp((s) => s.drawings[message.id]);
  const [open, setOpen] = useState<number | null>(null);

  const made = message.pictures?.length ?? 0;
  const asked = message.drawing;
  const total = running ? Math.max(asked?.count ?? 1, made) : made;
  if (total === 0) return null;

  // One picture takes the room it needs, several go two by two; a tall one stays in view.
  const { width, height } = asked ?? message.pictures?.[0] ?? { width: 1, height: 1 };
  const ratio = width / height;
  const columns = total > 1 ? 2 : 1;
  const side = columns === 1 ? Math.min(560, 460 * ratio) : Math.min(300, 340 * ratio);
  const current = progress?.number ?? made + 1;

  return (
    <div
      className="grid"
      style={{
        gap: GAP,
        gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
        maxWidth: Math.round(side * columns + GAP * (columns - 1)),
      }}
    >
      {message.pictures?.map((picture, i) => (
        <PictureTile
          key={picture.file}
          threadId={threadId}
          picture={picture}
          prompt={prompt}
          number={i + 1}
          onOpen={() => setOpen(i)}
        />
      ))}
      {Array.from({ length: total - made }, (_, i) => made + i + 1).map((number) => (
        <div
          key={number}
          className="relative flex items-center justify-center overflow-hidden rounded-lg border border-line bg-panel"
          style={{ aspectRatio: ratio }}
        >
          {number === current ? (
            <PictureUnderWay progress={progress ?? null} />
          ) : (
            <span className="text-[11.5px] text-faint">{t("picture.next", { number })}</span>
          )}
        </div>
      ))}
      {open !== null && message.pictures?.[open] && (
        <LargeView
          threadId={threadId}
          pictures={message.pictures}
          prompt={prompt}
          index={open}
          onMove={setOpen}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  );
}

/** The pictures the user joined to a message, above its text. */
export function JoinedPictures({ threadId, message }: { threadId: string; message: Message }) {
  const [open, setOpen] = useState<number | null>(null);
  const pictures = message.attachments ?? [];
  const tall = pictures.length > 1 ? 120 : 220;
  return (
    <div className="flex flex-wrap justify-end" style={{ gap: GAP }}>
      {pictures.map((picture, i) => {
        // A very long or very tall one is cut here, and whole once opened.
        const ratio = Math.min(2, Math.max(0.6, picture.width / picture.height));
        return (
          <div key={picture.file} style={{ width: Math.round(tall * ratio) }}>
            <PictureTile
              threadId={threadId}
              picture={picture}
              ratio={ratio}
              prompt={message.content}
              number={i + 1}
              onOpen={() => setOpen(i)}
            />
          </div>
        );
      })}
      {open !== null && pictures[open] && (
        <LargeView
          threadId={threadId}
          pictures={pictures}
          prompt={message.content}
          index={open}
          onMove={setOpen}
          onClose={() => setOpen(null)}
        />
      )}
    </div>
  );
}

/** Where the picture being made stands, in words. */
function stageText({ t }: Translator, progress: DrawingProgress | null): string {
  switch (progress?.stage) {
    case "loading":
      return t("picture.stageLoading");
    case "reading":
      return t("picture.stageReading");
    case "drawing":
      return progress.step !== null && progress.steps !== null
        ? t("picture.stageDrawing", { step: progress.step, steps: progress.steps })
        : t("picture.stageDrawingPlain");
    case "finishing":
      return t("picture.stageFinishing");
    default:
      return t("picture.stagePreparing");
  }
}

function PictureUnderWay({ progress }: { progress: DrawingProgress | null }) {
  const tr = useT();
  const measured = progress?.stage === "drawing" && progress.step !== null && progress.steps !== null;
  return (
    <>
      {progress?.preview && (
        <img src={progress.preview} alt="" className="absolute inset-0 size-full object-cover blur-[2px]" />
      )}
      <div className="absolute inset-x-0 top-0">
        <ProgressBar
          progress={measured ? { message: "", done: progress.step ?? 0, total: progress.steps } : null}
        />
      </div>
      <span
        role="status"
        className={cx(
          "flex items-center gap-1.5 text-[11.5px]",
          progress?.preview
            ? "absolute bottom-2 left-2 max-w-[calc(100%-1rem)] rounded-md bg-bg/80 px-2 py-1 text-text"
            : "px-3 text-center text-muted",
        )}
      >
        <Spinner size={12} className="shrink-0" />
        <span className="min-w-0 truncate tabular-nums">{stageText(tr, progress)}</span>
      </span>
    </>
  );
}

function PictureTile({
  threadId,
  picture,
  ratio = picture.width / picture.height,
  prompt,
  number,
  onOpen,
}: {
  threadId: string;
  picture: Shown;
  /** The shape of the tile, when it isn't the picture's. */
  ratio?: number;
  prompt: string;
  number: number;
  onOpen: () => void;
}) {
  const { t } = useT();
  const [missing, setMissing] = useState(false);
  const shape = { aspectRatio: ratio };

  if (missing) {
    return (
      <div
        className="flex flex-col items-center justify-center gap-2 rounded-lg border border-dashed border-line px-4 text-center text-[11.5px] leading-relaxed text-faint"
        style={shape}
      >
        <ImageOff size={18} />
        {t("picture.missing")}
      </div>
    );
  }

  return (
    <div className="group relative overflow-hidden rounded-lg border border-line bg-panel" style={shape}>
      <button type="button" title={t("picture.open")} onClick={onOpen} className="block size-full cursor-zoom-in">
        <img
          src={pictureUrl(threadId, picture.file)}
          alt={prompt || t("picture.title")}
          onError={() => setMissing(true)}
          className="size-full object-cover"
        />
      </button>
      <div className="absolute right-1.5 bottom-1.5 flex rounded-md bg-bg/80 opacity-0 transition-opacity group-focus-within:opacity-100 group-hover:opacity-100">
        <PictureActions threadId={threadId} picture={picture} prompt={prompt} number={number} />
      </div>
    </div>
  );
}

/** Put it in the message box, to change it or show it; save as; copy where the webview knows how to. */
function PictureActions({
  threadId,
  picture,
  prompt,
  number,
  onReuse,
}: {
  threadId: string;
  picture: Shown;
  prompt: string;
  number: number;
  /** Before the picture goes to the message box. */
  onReuse?: () => void;
}) {
  const { t } = useT();
  const draws = useApp((s) => makesPictures(s.model));
  const { notify, inform } = useApp.getState();
  const [copied, setCopied] = useState(false);

  async function keep() {
    try {
      if (await savePicture(threadId, picture.file, prompt, number)) inform(t("picture.saved"));
    } catch (error) {
      notify(error);
    }
  }

  async function copy() {
    try {
      await copyPicture(threadId, picture.file);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      notify(error);
    }
  }

  return (
    <>
      <IconButton
        title={t(draws ? "picture.change" : "picture.joinAgain")}
        onClick={() => {
          onReuse?.();
          void useDraft.getState().bringBack(threadId, picture);
        }}
      >
        {draws ? <WandSparkles size={14} /> : <ImagePlus size={14} />}
      </IconButton>
      <IconButton title={t("picture.saveAs")} onClick={() => void keep()}>
        <Download size={14} />
      </IconButton>
      {canCopyPictures && (
        <IconButton title={t(copied ? "common.copied" : "picture.copy")} onClick={() => void copy()}>
          {copied ? <Check size={14} /> : <Copy size={14} />}
        </IconButton>
      )}
    </>
  );
}

/** A picture as large as the window allows; the arrows go through those of the answer. */
function LargeView({
  threadId,
  pictures,
  prompt,
  index,
  onMove,
  onClose,
}: {
  threadId: string;
  pictures: Shown[];
  prompt: string;
  index: number;
  onMove: (index: number) => void;
  onClose: () => void;
}) {
  const { t } = useT();
  const root = useRef<HTMLDivElement>(null);
  const picture = pictures[index];
  const several = pictures.length > 1;
  const move = (by: number) => onMove((index + by + pictures.length) % pictures.length);

  const act = useRef({ move, onClose });
  act.current = { move, onClose };
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    root.current?.focus();
    // Before the rest of the app: Escape only closes this view.
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") act.current.onClose();
      else if (event.key === "ArrowLeft") act.current.move(-1);
      else if (event.key === "ArrowRight") act.current.move(1);
      else return;
      event.preventDefault();
      event.stopPropagation();
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      before?.focus();
    };
  }, []);

  // In a portal: the conversation scrolls, and must not clip or move it.
  return createPortal(
    <div
      ref={root}
      role="dialog"
      aria-modal="true"
      aria-label={t("picture.title")}
      tabIndex={-1}
      className="fixed inset-0 z-40 flex flex-col bg-bg/95 outline-none"
    >
      <header className="flex h-12 shrink-0 items-center gap-1 px-3">
        <span className="min-w-0 flex-1 truncate pl-1 text-[12px] text-muted" title={prompt}>
          {prompt}
        </span>
        <PictureActions
          key={picture.file}
          threadId={threadId}
          picture={picture}
          prompt={prompt}
          number={index + 1}
          onReuse={onClose}
        />
        <IconButton title={t("common.close")} onClick={onClose}>
          <X size={15} />
        </IconButton>
      </header>
      <div
        className="flex min-h-0 flex-1 items-center gap-2 px-3"
        onClick={(event) => event.target === event.currentTarget && onClose()}
      >
        {several && (
          <Arrow title={t("picture.previous")} onClick={() => move(-1)}>
            <ChevronLeft size={20} />
          </Arrow>
        )}
        <div
          className="flex h-full min-w-0 flex-1 items-center justify-center"
          onClick={(event) => event.target === event.currentTarget && onClose()}
        >
          <img
            src={pictureUrl(threadId, picture.file)}
            alt={prompt || t("picture.title")}
            className="max-h-full max-w-full rounded-lg object-contain"
          />
        </div>
        {several && (
          <Arrow title={t("picture.following")} onClick={() => move(1)}>
            <ChevronRight size={20} />
          </Arrow>
        )}
      </div>
      <footer className="selectable flex h-10 shrink-0 items-center justify-center gap-1.5 text-[11.5px] text-faint tabular-nums">
        {several && <span>{t("picture.position", { number: index + 1, count: pictures.length })} ·</span>}
        <span>{t("picture.dimensions", { width: String(picture.width), height: String(picture.height) })}</span>
        {picture.seed !== undefined && (
          <span title={t("picture.seedHint")}>· {t("picture.seed", { seed: String(picture.seed) })}</span>
        )}
      </footer>
    </div>,
    document.body,
  );
}

function Arrow({ title, onClick, children }: { title: string; onClick: () => void; children: ReactNode }) {
  return (
    <IconButton className="size-9" title={title} onClick={onClick}>
      {children}
    </IconButton>
  );
}
