import { useEffect, useRef, useState } from "react";
import { type Key, useT } from "../i18n";
import { useDraft } from "../lib/draft";
import { COUNTS, DIMENSIONS, PICTURE_SIZES, type PictureSize, SHAPES, type Shape, dimensions, usePicture } from "../lib/picture";
import { Segmented } from "./controls";
import { cx } from "./ui";

const SHAPE_NAMES: Record<Shape, Key> = {
  square: "picture.square",
  portrait: "picture.portrait",
  landscape: "picture.landscape",
  tall: "picture.tall",
  wide: "picture.wide",
};
const SIZE_NAMES: Record<PictureSize, Key> = { small: "picture.small", normal: "picture.normal" };
const SIZE_HINTS: Record<PictureSize, Key> = { small: "picture.smallHint", normal: "picture.normalHint" };

/**
 * What to ask of an image model with the messages sent: shape, size and number of pictures
 * (remembered). With pictures to change, the result has the shape of the first one.
 */
export function PictureMenu() {
  const { t } = useT();
  const shape = usePicture((s) => s.shape);
  const size = usePicture((s) => s.size);
  const count = usePicture((s) => s.count);
  const choose = usePicture((s) => s.choose);
  const from = useDraft((s) => s.pictures[0]);
  const several = useDraft((s) => s.pictures.length > 1);
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const shapes = useRef<HTMLDivElement>(null);
  const [width, height] = dimensions(size, shape, from);
  const likeIt = t(several ? "picture.likeFirst" : "picture.likeJoined");

  // Like the other panels of the message box: open until a click elsewhere or Escape.
  useEffect(() => {
    if (!open) return;
    shapes.current?.querySelector<HTMLElement>("[aria-checked=true]")?.focus();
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

  return (
    <div ref={root} className="shrink-0 @2xl:relative">
      <button
        type="button"
        aria-expanded={open}
        aria-haspopup="dialog"
        title={t("picture.button")}
        onClick={() => setOpen((value) => !value)}
        className="flex items-center gap-1.5 rounded-md px-2 py-1 text-[12px] text-muted transition-colors hover:bg-hover hover:text-text"
      >
        <Frame width={width} height={height} box={13} className="border-accent" />
        <span className="hidden whitespace-nowrap @lg:inline">{from ? likeIt : t(SHAPE_NAMES[shape])}</span>
        <span className="tabular-nums">× {count}</span>
      </button>

      {open && (
        <div
          role="dialog"
          aria-label={t("picture.title")}
          className="absolute right-0 bottom-full z-30 mb-2 max-h-[calc(100vh-5rem)] w-88 max-w-full overflow-y-auto rounded-xl border border-line bg-elev p-3 text-[12px] shadow-2xl shadow-shade @2xl:max-w-none"
        >
          <div className="flex items-baseline justify-between gap-2">
            <span className="text-[12.5px] text-text">{t("picture.shape")}</span>
            <span className="text-[11px] text-faint tabular-nums">
              {t("picture.dimensions", { width: String(width), height: String(height) })}
            </span>
          </div>
          {from ? (
            <p className="mt-1.5 flex items-center gap-2.5 text-muted">
              <span className="flex size-7 shrink-0 items-center justify-center">
                <Frame width={width} height={height} box={26} className="border-accent bg-accent/15" />
              </span>
              {likeIt}
            </p>
          ) : (
            <div ref={shapes} role="radiogroup" aria-label={t("picture.shape")} className="mt-1.5 grid grid-cols-5 gap-1">
              {SHAPES.map((value) => {
                const chosen = value === shape;
                const [w, h] = DIMENSIONS.normal[value];
                return (
                  <button
                    key={value}
                    type="button"
                    role="radio"
                    aria-checked={chosen}
                    onClick={() => choose({ shape: value })}
                    className={cx(
                      "flex min-w-0 flex-col items-center gap-1.5 rounded-lg px-1 pt-2.5 pb-1.5 outline-none hover:bg-hover focus-visible:bg-hover",
                      chosen ? "bg-hover text-text" : "text-muted",
                    )}
                  >
                    <span className="flex h-7 items-center">
                      <Frame width={w} height={h} box={26} className={chosen ? "border-accent bg-accent/15" : "border-faint"} />
                    </span>
                    <span className="max-w-full truncate text-[11px]">{t(SHAPE_NAMES[value])}</span>
                  </button>
                );
              })}
            </div>
          )}

          <div className="mt-3 flex items-center justify-between gap-2 border-t border-line pt-3">
            <span className="text-[12.5px] text-text">{t("picture.size")}</span>
            <Segmented
              label={t("picture.size")}
              value={size}
              options={PICTURE_SIZES.map((value) => ({ value, label: t(SIZE_NAMES[value]), title: t(SIZE_HINTS[value]) }))}
              onChange={(value) => choose({ size: value })}
            />
          </div>
          <p className="mt-1 text-[11.5px] leading-relaxed text-muted">{t(SIZE_HINTS[size])}</p>

          <div className="mt-3 flex items-center justify-between gap-2 border-t border-line pt-3">
            <span className="text-[12.5px] text-text">{t("picture.count")}</span>
            <Segmented
              label={t("picture.count")}
              value={count}
              options={COUNTS.map((value) => ({ value, label: value }))}
              onChange={(value) => choose({ count: value })}
            />
          </div>
          <p className="mt-1 text-[11.5px] leading-relaxed text-muted">{t("picture.countHint")}</p>
        </div>
      )}
    </div>
  );
}

/** A small frame with the shape of a picture; `box` is the side it fits in. */
function Frame({ width, height, box, className }: { width: number; height: number; box: number; className?: string }) {
  const scale = box / Math.max(width, height);
  return (
    <span
      aria-hidden
      className={cx("inline-block shrink-0 rounded-[2.5px] border-[1.5px]", className)}
      style={{ width: Math.round(width * scale), height: Math.round(height * scale) }}
    />
  );
}
