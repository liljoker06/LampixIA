import { Heart } from "lucide-react";
import { useT } from "../i18n";
import { useFavorites } from "../lib/favorites";
import type { ModelSummary } from "../lib/types";
import { IconButton } from "./ui";

/** Keeps a model among the user's favorites, or takes it out. */
export function FavoriteButton({ model, className }: { model: ModelSummary; className?: string }) {
  const { t } = useT();
  const liked = useFavorites((s) => s.models.some(({ id }) => id === model.id));
  const toggle = useFavorites((s) => s.toggle);
  return (
    <IconButton
      title={t(liked ? "hub.unlike" : "hub.like")}
      aria-pressed={liked}
      onClick={() => toggle(model)}
      className={className}
    >
      <Heart size={15} fill={liked ? "currentColor" : "none"} className={liked ? "text-accent" : undefined} />
    </IconButton>
  );
}
