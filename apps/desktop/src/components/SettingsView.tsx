import { openUrl } from "@tauri-apps/plugin-opener";
import { CircleCheck, ExternalLink, Eye, EyeOff, KeyRound, LogOut, RefreshCw, ShieldCheck, TriangleAlert } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { errorText } from "../lib/format";
import { useHub } from "../lib/hub";
import { useSettings } from "../lib/settings";
import { useApp } from "../lib/store";
import { Button, Spinner } from "./controls";
import { IconButton, cx } from "./ui";

const TOKENS_URL = "https://huggingface.co/settings/tokens";

/** Paramètres: for now, the optional Hugging Face token for gated models. */
export function SettingsView() {
  useEffect(() => {
    void useSettings.getState().loadHf();
    void useHub.getState().loadHardware();
  }, []);

  return (
    <main className="flex min-w-0 flex-1 flex-col">
      <header className="flex h-12 shrink-0 items-center gap-3 px-5">
        <span className="font-medium">Paramètres</span>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-6">
        <div className="mx-auto max-w-2xl space-y-6">
          <HuggingFaceSection />
        </div>
      </div>
    </main>
  );
}

function HuggingFaceSection() {
  const hf = useSettings((s) => s.hf);
  const loading = useSettings((s) => s.hfLoading);
  const loadError = useSettings((s) => s.hfError);
  const saving = useSettings((s) => s.hfSaving);
  const loadHf = useSettings((s) => s.loadHf);
  const os = useHub((s) => s.hardware?.hardware.os ?? "");

  return (
    <section className="rounded-xl border border-line bg-panel">
      <div className="flex items-start gap-3 border-b border-line px-4 py-3">
        <span className="mt-0.5 text-accent">
          <KeyRound size={16} />
        </span>
        <div className="min-w-0 flex-1">
          <h2 className="text-[13.5px] font-medium text-text">Jeton Hugging Face</h2>
          <p className="mt-0.5 text-[12px] leading-relaxed text-muted">
            Facultatif. Il ne sert qu'aux modèles à accès restreint, dont l'auteur demande d'accepter des conditions
            sur Hugging Face. Tous les autres modèles se téléchargent sans compte.
          </p>
        </div>
        <IconButton title="Actualiser" onClick={() => void loadHf()}>
          <RefreshCw size={13} className={loading ? "animate-spin" : undefined} />
        </IconButton>
      </div>

      <div className="space-y-4 px-4 py-4">
        <Status />
        {loadError && !hf && (
          <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
            <TriangleAlert size={13} className="mt-0.5 shrink-0" />
            Impossible de lire l'état du jeton : {loadError}
          </p>
        )}
        <TokenForm replacing={!!hf?.set} disabled={saving} />

        <ul className="space-y-1.5 text-[11.5px] leading-relaxed text-faint">
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>
              Rangé dans {keychainName(os)}, jamais dans les fichiers de LampixIA, et envoyé uniquement à
              huggingface.co.
            </span>
          </li>
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>
              Un jeton en lecture seule (« Read ») suffit. Crée-le sur{" "}
              <button
                type="button"
                onClick={() => void openUrl(TOKENS_URL)}
                className="inline-flex items-center gap-0.5 text-accent underline underline-offset-2"
              >
                huggingface.co/settings/tokens <ExternalLink size={10} />
              </button>
              .
            </span>
          </li>
          <li className="flex gap-1.5">
            <ShieldCheck size={13} className="mt-0.5 shrink-0 text-emerald-400/70" />
            <span>
              Avec le jeton, il faut encore accepter les conditions de chaque modèle restreint sur sa page Hugging Face.
            </span>
          </li>
        </ul>
      </div>
    </section>
  );
}

function Status() {
  const hf = useSettings((s) => s.hf);
  const loading = useSettings((s) => s.hfLoading);
  const saving = useSettings((s) => s.hfSaving);
  const clearHf = useSettings((s) => s.clearHf);
  const notify = useApp((s) => s.notify);
  const inform = useApp((s) => s.inform);

  if (!hf) {
    return loading ? (
      <div className="flex items-center gap-2 text-[12px] text-muted">
        <Spinner size={13} /> Lecture du trousseau…
      </div>
    ) : null;
  }

  async function remove() {
    try {
      await clearHf();
      inform("Jeton Hugging Face retiré.");
    } catch (error) {
      notify(error);
    }
  }

  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <span
          className={cx(
            "inline-flex h-6 items-center gap-1.5 rounded-full border px-2.5 text-[12px]",
            hf.set ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300" : "border-line text-muted",
          )}
        >
          {hf.set && <CircleCheck size={12} />}
          {hf.set ? (hf.user ? `Connecté en tant que ${hf.user}` : "Jeton enregistré") : "Aucun jeton"}
        </span>
        {hf.set && (
          <Button variant="danger" icon={<LogOut size={12} />} busy={saving} onClick={() => void remove()}>
            Retirer le jeton
          </Button>
        )}
      </div>
      {hf.error && (
        <p className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-amber-200/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {hf.error}
        </p>
      )}
    </div>
  );
}

function TokenForm({ replacing, disabled }: { replacing: boolean; disabled: boolean }) {
  const saveHf = useSettings((s) => s.saveHf);
  const inform = useApp((s) => s.inform);
  // Local to this form only: cleared as soon as the backend has it.
  const [token, setToken] = useState("");
  const [visible, setVisible] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const saving = useSettings((s) => s.hfSaving);

  async function submit(event: FormEvent) {
    event.preventDefault();
    const value = token.trim();
    if (!value) return;
    setError(null);
    try {
      const status = await saveHf(value);
      setToken("");
      setVisible(false);
      inform(status.user ? `Jeton enregistré : connecté en tant que ${status.user}.` : "Jeton enregistré.");
    } catch (err) {
      setError(errorText(err));
    }
  }

  return (
    <form onSubmit={(e) => void submit(e)} className="space-y-2">
      <label className="block text-[11.5px] text-muted" htmlFor="hf-token">
        {replacing ? "Remplacer le jeton" : "Jeton d'accès"}
      </label>
      <div className="flex gap-2">
        <div className="flex min-w-0 flex-1 items-center rounded-md border border-line bg-bg focus-within:border-faint">
          <input
            id="hf-token"
            type={visible ? "text" : "password"}
            value={token}
            onChange={(e) => {
              setToken(e.target.value);
              setError(null);
            }}
            placeholder="hf_…"
            autoComplete="off"
            spellCheck={false}
            disabled={disabled}
            className="h-7 min-w-0 flex-1 bg-transparent px-2 font-mono text-[12px] text-text outline-none placeholder:text-faint"
          />
          <IconButton
            className="mr-0.5 size-6"
            title={visible ? "Masquer" : "Afficher"}
            onClick={() => setVisible((v) => !v)}
          >
            {visible ? <EyeOff size={13} /> : <Eye size={13} />}
          </IconButton>
        </div>
        <Button type="submit" variant="primary" busy={saving} disabled={!token.trim()}>
          Vérifier et enregistrer
        </Button>
      </div>
      {error && (
        <p role="alert" className="selectable flex items-start gap-1.5 text-[12px] leading-relaxed text-red-300/90">
          <TriangleAlert size={13} className="mt-0.5 shrink-0" />
          {error}
        </p>
      )}
    </form>
  );
}

/** Where the backend keeps the token, in the words of each OS. */
function keychainName(os: string): string {
  if (/win/i.test(os)) return "le Gestionnaire d'identification de Windows";
  if (/mac|darwin|os x/i.test(os)) return "le Trousseau de macOS";
  if (/linux|ubuntu|debian|fedora|arch/i.test(os)) return "le trousseau du système (Secret Service)";
  return "le trousseau du système (Gestionnaire d'identification Windows, Trousseau macOS ou Secret Service sous Linux)";
}
