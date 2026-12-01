import { CircleUserRound, X } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { fetchMe, login, logout } from "../api";
import { clearUserStorage } from "../storage";
import type { CurrentUser } from "../types";

export function AccountAccess({
  user,
  onChange,
}: {
  user: CurrentUser | null;
  onChange: (user: CurrentUser | null) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let controller: AbortController | undefined;
    function restore() {
      controller?.abort();
      const ctrl = new AbortController();
      controller = ctrl;
      fetchMe(ctrl.signal)
        .then((me) => {
          if (!ctrl.signal.aborted) onChange(me);
        })
        .catch(() => {});
    }
    restore();
    window.addEventListener("session-ended", restore);
    return () => {
      controller?.abort();
      window.removeEventListener("session-ended", restore);
    };
  }, [onChange]);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const data = new FormData(form);
    setBusy(true);
    setError("");
    try {
      onChange(
        await login(String(data.get("username")), String(data.get("password")))
      );
      form.reset();
      dialog.current?.close();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Błąd logowania.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <button
        type="button"
        aria-label={user ? `Konto: ${user.username}` : "Zaloguj się"}
        title={user ? `Zalogowano jako ${user.username}` : "Zaloguj się"}
        className={`inline-flex h-8 cursor-pointer items-center justify-center gap-1.5 rounded-md transition-colors ${
          user
            ? "border border-accent/35 bg-accent-soft px-2.5 text-xs font-medium text-accent"
            : "px-2.5 text-xs font-medium text-ink-muted hover:bg-subtle hover:text-ink"
        }`}
        onClick={() => {
          setError("");
          dialog.current?.showModal();
        }}
      >
        <CircleUserRound className="size-3.5" />
        <span className="max-w-28 truncate">
          {user ? user.username : "Zaloguj"}
        </span>
        {user?.is_admin && <span className="opacity-70">· admin</span>}
        {user && !user.is_admin && user.is_instructor && (
          <span className="opacity-70">· ćwiczeniowiec</span>
        )}
      </button>

      <dialog
        ref={dialog}
        aria-labelledby="account-title"
        className="admin-dialog"
        onCancel={(e) => {
          if (busy) e.preventDefault();
        }}
        onClick={(e) => {
          if (e.target === dialog.current && !busy) {
            dialog.current?.close();
          }
        }}
      >
        <div className="mb-4 flex items-center justify-between gap-2">
          <h2 id="account-title" className="text-sm font-semibold tracking-tight text-ink">
            {user ? "Twoje konto" : "Logowanie"}
          </h2>
          <button
            type="button"
            disabled={busy}
            aria-label="Zamknij"
            onClick={() => dialog.current?.close()}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
          >
            <X className="size-4" />
          </button>
        </div>

        {user ? (
          <div className="space-y-4 text-xs text-ink-soft">
            <p>
              Zalogowano jako <strong className="text-ink">{user.username}</strong>
              {user.is_admin
                ? " (administrator)"
                : user.is_instructor && " (ćwiczeniowiec)"}.
            </p>
            <div className="flex items-center justify-end gap-2">
              <button
                type="button"
                className="btn-secondary"
                onClick={() => dialog.current?.close()}
              >
                Anuluj
              </button>
              <button
                type="button"
                disabled={busy}
                className="btn-primary"
                onClick={async () => {
                  setBusy(true);
                  try {
                    await logout();
                  } finally {
                    clearUserStorage(user.id);
                    setBusy(false);
                    onChange(null);
                    dialog.current?.close();
                  }
                }}
              >
                Wyloguj
              </button>
            </div>
          </div>
        ) : (
          <form onSubmit={submit} className="admin-form">
            <label>
              Login
              <input
                name="username"
                autoComplete="username"
                autoCapitalize="none"
                spellCheck={false}
                required
                autoFocus
              />
            </label>
            <label>
              Hasło
              <input
                name="password"
                type="password"
                autoComplete="current-password"
                required
              />
            </label>
            {error && <p role="alert" className="text-xs">{error}</p>}
            <p className="text-[11px] text-ink-muted">
              Konto zakłada prowadzący zajęcia.
            </p>
            <div className="flex items-center justify-end gap-2 pt-1">
              <button
                type="button"
                disabled={busy}
                className="btn-secondary"
                onClick={() => dialog.current?.close()}
              >
                Anuluj
              </button>
              <button type="submit" disabled={busy} className="btn-primary">
                {busy ? "Logowanie…" : "Zaloguj"}
              </button>
            </div>
          </form>
        )}
      </dialog>
    </>
  );
}
