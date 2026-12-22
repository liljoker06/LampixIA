import { Ellipsis } from "lucide-react";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { IconButton, cx } from "./ui";

export interface MenuItem {
  label: string;
  icon: ReactNode;
  run: () => void;
  danger?: boolean;
  disabled?: boolean;
}

/** Actions behind a "…" button. Groups are set apart by a line. */
export function Menu({ title, groups, className }: { title: string; groups: MenuItem[][]; className?: string }) {
  const [open, setOpen] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  return (
    <>
      <IconButton
        ref={button}
        title={title}
        aria-label={title}
        aria-haspopup="menu"
        aria-expanded={open}
        className={cx("size-6", open && "bg-hover text-text", className)}
        onClick={() => setOpen((shown) => !shown)}
      >
        <Ellipsis size={14} />
      </IconButton>
      {open && <Items title={title} groups={groups} anchor={button.current} onClose={() => setOpen(false)} />}
    </>
  );
}

function Items({
  title,
  groups,
  anchor,
  onClose,
}: {
  title: string;
  groups: MenuItem[][];
  anchor: HTMLElement | null;
  onClose: () => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  // Against the window: the list it opens from scrolls, and would cut it.
  const [place, setPlace] = useState<{ left: number; top: number }>();

  useLayoutEffect(() => {
    const box = root.current;
    if (!box || !anchor) return;
    const from = anchor.getBoundingClientRect();
    const below = from.bottom + 4;
    const top = below + box.offsetHeight > window.innerHeight - 8 ? from.top - 4 - box.offsetHeight : below;
    setPlace({ left: Math.min(from.left, window.innerWidth - box.offsetWidth - 8), top: Math.max(8, top) });
    box.querySelector<HTMLElement>("[role=menuitem]:not(:disabled)")?.focus();
  }, [anchor]);

  useEffect(() => {
    const outside = (e: Event) => {
      if (!root.current?.contains(e.target as Node) && !anchor?.contains(e.target as Node)) onClose();
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        onClose();
        anchor?.focus();
      }
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      const items = [...(root.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not(:disabled)") ?? [])];
      const at = items.indexOf(document.activeElement as HTMLElement);
      items[(at + (e.key === "ArrowDown" ? 1 : items.length - 1)) % items.length]?.focus();
    };
    document.addEventListener("pointerdown", outside);
    document.addEventListener("scroll", outside, true);
    document.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", onClose);
    return () => {
      document.removeEventListener("pointerdown", outside);
      document.removeEventListener("scroll", outside, true);
      document.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", onClose);
    };
  }, [anchor, onClose]);

  return (
    <div
      ref={root}
      role="menu"
      aria-label={title}
      style={place ?? { visibility: "hidden" }}
      className="fixed z-40 max-w-72 min-w-52 divide-y divide-line rounded-lg border border-line bg-panel text-[12.5px] shadow-lg shadow-shade"
    >
      {groups.map((items, i) => (
        <div key={i} className="p-1">
          {items.map((item) => (
            <button
              key={item.label}
              type="button"
              role="menuitem"
              disabled={item.disabled}
              onClick={() => {
                onClose();
                item.run();
              }}
              className={cx(
                "flex min-h-7 w-full items-center gap-2 rounded-md px-2 py-1 text-left outline-none disabled:opacity-40",
                item.danger ? "text-red-300 hover:bg-red-500/10 focus:bg-red-500/10" : "text-text hover:bg-hover focus:bg-hover",
              )}
            >
              <span className="flex w-4 shrink-0 justify-center">{item.icon}</span>
              <span className="min-w-0">{item.label}</span>
            </button>
          ))}
        </div>
      ))}
    </div>
  );
}
