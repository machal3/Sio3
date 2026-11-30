import { KeyRound } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { adminTokenKey, readAdminToken, verifyAdmin } from "../api";

export function AdminAccess({ active, onChange }: {
  active: boolean;
  onChange: (active: boolean) => void;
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
      const token = readAdminToken();
      onChange(false);
      if (!token) return;
      verifyAdmin(token, ctrl.signal).then(valid => {
        if (ctrl.signal.aborted || token !== readAdminToken()) return;
        if (!valid) localStorage.removeItem(adminTokenKey);
        onChange(valid);
      }).catch(() => {});
    }
    const storageChanged = (event: StorageEvent) => {
      if (event.key === adminTokenKey || event.key === null) restore();
    };
    restore();
    window.addEventListener("storage", storageChanged);
    window.addEventListener("admin-session-ended", restore);
    return () => {
      controller?.abort();
      window.removeEventListener("storage", storageChanged);
      window.removeEventListener("admin-session-ended", restore);
    };
  }, [onChange]);

  async function login(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const token = String(new FormData(form).get("token")).trim();
    setBusy(true);
    setError("");
    try {
      if (!await verifyAdmin(token)) throw new Error("Nieprawidłowy token administratora.");
      localStorage.setItem(adminTokenKey, token);
      onChange(true);
      form.reset();
      dialog.current?.close();
    } catch (err) { setError(err instanceof Error ? err.message : "Błąd logowania."); }
    finally { setBusy(false); }
  }

  return <>
    <button type="button" aria-label="Admin" title="Admin" aria-pressed={active}
      className={`flex items-center gap-1 text-xs cursor-pointer ${active ? "text-sky-600" : ""}`}
      onClick={() => { setError(""); dialog.current?.showModal(); }}>
      <KeyRound size={16} /><span className="hidden sm:inline">Admin</span>
    </button>
    <dialog ref={dialog} aria-labelledby="admin-title" className="admin-dialog" onCancel={e => { if (busy) e.preventDefault(); }}>
      <h2 id="admin-title" className="text-lg font-semibold mb-4">Panel administratora</h2>
      {active ? <button className="action" onClick={() => {
        localStorage.removeItem(adminTokenKey); onChange(false); dialog.current?.close();
      }}>Wyłącz tryb admina</button> :
        <form onSubmit={login} className="admin-form">
          <label>Token administratora<input name="token" type="password" autoComplete="off" required autoFocus /></label>
          {error && <p role="alert">{error}</p>}
          <button disabled={busy} className="action">Włącz tryb admina</button>
        </form>}
      <button disabled={busy} className="mt-3 text-sm underline" onClick={() => dialog.current?.close()}>Zamknij</button>
    </dialog>
  </>;
}
