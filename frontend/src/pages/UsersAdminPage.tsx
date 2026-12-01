import { useCallback, useEffect, useState, type FormEvent } from "react";
import {
  createUsers,
  deleteUser,
  fetchGroups,
  listUsers,
  resetUserPassword,
  setUserInstructor,
} from "../api";
import type { AdminUser, CreatedUserCredentials, GroupSummary } from "../types";

export function UsersAdminPage({ currentUserId }: { currentUserId: number }) {
  const [users, setUsers] = useState<AdminUser[]>([]);
  const [credentials, setCredentials] = useState<CreatedUserCredentials[]>([]);
  const [skipped, setSkipped] = useState<string[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState<number | null>(null);
  const [groups, setGroups] = useState<GroupSummary[]>([]);
  const [groupNotice, setGroupNotice] = useState("");

  useEffect(() => {
    const ctrl = new AbortController();
    fetchGroups(ctrl.signal)
      .then(setGroups)
      .catch(() => {}); // Bez listy grup tworzenie kont nadal działa.
    return () => ctrl.abort();
  }, []);

  const reload = useCallback(() => {
    listUsers()
      .then(setUsers)
      .catch((err: Error) => setError(err.message));
  }, []);

  useEffect(reload, [reload]);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await action();
      reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Operacja nie powiodła się.");
    } finally {
      setBusy(false);
    }
  }

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const fd = new FormData(form);
    const usernames = String(fd.get("usernames"))
      .split(/[\s,;]+/)
      .filter(Boolean);
    const groupId = Number(fd.get("group_id")) || undefined;
    run(async () => {
      const res = await createUsers(usernames, groupId);
      setCredentials(res.created);
      setSkipped(res.skipped);
      const group = groups.find((g) => g.id === groupId);
      setGroupNotice(
        group && res.added_to_group !== undefined
          ? `Dodano do grupy „${group.name}”: ${res.added_to_group}.`
          : ""
      );
      form.reset();
    });
  }

  const credentialsText = credentials
    .map((c) => `${c.username}\t${c.password}`)
    .join("\n");

  return (
    <section className="mx-auto w-full max-w-6xl space-y-6 px-4 py-8 sm:px-6">
      <h1 className="text-xl font-semibold tracking-tight">Użytkownicy</h1>

      <form onSubmit={submit} className="group-panel admin-form max-w-2xl">
        <label>
          Nowe konta — loginy oddzielone spacją, przecinkiem lub nową linią
          <textarea
            name="usernames"
            rows={5}
            required
            spellCheck={false}
            className="field font-mono"
            placeholder={"123456\n123457\njan.kowalski"}
          />
        </label>
        <label>
          Dodaj też do grupy (nowe i istniejące konta z listy)
          <select name="group_id" defaultValue="" className="field">
            <option value="">— bez grupy —</option>
            {groups.map((g) => (
              <option key={g.id} value={g.id}>
                {g.name}
                {g.is_public ? "" : " (prywatna)"}
              </option>
            ))}
          </select>
        </label>
        <div>
          <button className="btn-primary" disabled={busy}>
            {busy ? "Tworzenie…" : "Utwórz konta"}
          </button>
        </div>
      </form>

      {error && (
        <p role="alert" className="text-sm text-red-700 dark:text-red-400">
          {error}
        </p>
      )}

      {(credentials.length > 0 || skipped.length > 0 || groupNotice) && (
        <div className="group-panel max-w-2xl space-y-3 text-sm">
          {credentials.length > 0 && (
            <>
              <p className="font-medium">
                Hasła są widoczne tylko teraz — skopiuj je i przekaż studentom.
              </p>
              <textarea
                readOnly
                rows={Math.min(credentials.length + 1, 15)}
                value={credentialsText}
                onFocus={(e) => e.currentTarget.select()}
                className="field w-full font-mono text-xs"
                aria-label="Loginy i hasła"
              />
              <button
                type="button"
                className="btn-secondary"
                onClick={() => navigator.clipboard?.writeText(credentialsText)}
              >
                Kopiuj
              </button>
            </>
          )}
          {groupNotice && <p className="text-ink-soft">{groupNotice}</p>}
          {skipped.length > 0 && (
            <p className="text-ink-muted">
              Pominięto istniejące konta (hasła bez zmian): {skipped.join(", ")}
            </p>
          )}
        </div>
      )}

      <div className="sheet overflow-x-auto">
        <table className="w-full text-sm">
          <thead className="bg-code-bg text-left text-xs text-ink-muted">
            <tr>
              <th className="px-4 py-2 font-medium">Login</th>
              <th className="px-4 py-2 font-medium">Rola</th>
              <th className="px-4 py-2 font-medium">Utworzono</th>
              <th className="px-4 py-2" />
            </tr>
          </thead>
          <tbody>
            {users.map((u) => (
              <tr key={u.id} className="border-t border-line">
                <td className="px-4 py-2 font-mono">{u.username}</td>
                <td className="px-4 py-2">
                  {u.is_admin ? "admin" : u.is_instructor ? "ćwiczeniowiec" : "student"}
                </td>
                <td className="px-4 py-2 text-ink-muted">
                  {new Date(u.created_at).toLocaleDateString("pl-PL")}
                </td>
                <td className="px-4 py-2">
                  <div className="flex justify-end gap-1.5">
                    {!u.is_admin && (
                      <button
                        type="button"
                        className="btn-ghost !h-7"
                        disabled={busy}
                        onClick={() =>
                          run(async () => {
                            await setUserInstructor(u.id, !u.is_instructor);
                          })
                        }
                      >
                        {u.is_instructor ? "Odbierz rolę ćwiczeniowca" : "Nadaj rolę ćwiczeniowca"}
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-ghost !h-7"
                      disabled={busy}
                      onClick={() =>
                        run(async () => {
                          setCredentials([await resetUserPassword(u.id)]);
                          setSkipped([]);
                        })
                      }
                    >
                      Nowe hasło
                    </button>
                    {u.id !== currentUserId && (
                      <button
                        type="button"
                        className="btn-ghost !h-7"
                        disabled={busy}
                        onBlur={() => setConfirmDelete(null)}
                        onClick={() =>
                          confirmDelete === u.id
                            ? run(() => deleteUser(u.id))
                            : setConfirmDelete(u.id)
                        }
                      >
                        {confirmDelete === u.id ? "Na pewno usunąć?" : "Usuń"}
                      </button>
                    )}
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}
