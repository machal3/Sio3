import { Trash2, X } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { addGroupMembers, listGroupMembers, removeGroupMember } from "../api";
import type { GroupMember } from "../types";

export function GroupMembersModal({
  groupId,
  groupName,
  isPublic,
  onClose,
}: {
  groupId: number;
  groupName: string;
  isPublic: boolean;
  onClose: () => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [members, setMembers] = useState<GroupMember[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [summary, setSummary] = useState("");
  const [filter, setFilter] = useState("");
  const [confirmRemove, setConfirmRemove] = useState<number | null>(null);

  useEffect(() => {
    dialogRef.current?.showModal();
    listGroupMembers(groupId)
      .then(setMembers)
      .catch((err: Error) => setError(err.message));
  }, [groupId]);

  async function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const usernames = String(new FormData(form).get("usernames"))
      .split(/[\s,;]+/)
      .filter(Boolean);
    setBusy(true);
    setError("");
    setSummary("");
    try {
      const res = await addGroupMembers(groupId, usernames);
      setMembers(res.members);
      const parts = [`Dodano: ${res.added.length}.`];
      if (res.already_members.length) parts.push(`Już w grupie: ${res.already_members.length}.`);
      if (res.unknown.length)
        parts.push(`Brak kont (załóż je w „Użytkownicy”): ${res.unknown.join(", ")}.`);
      setSummary(parts.join(" "));
      // Zostawiamy w polu tylko loginy bez kont, żeby łatwo je poprawić.
      form.reset();
      if (res.unknown.length) {
        (form.elements.namedItem("usernames") as HTMLTextAreaElement).value = res.unknown.join("\n");
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : "Nie udało się dodać członków.");
    } finally {
      setBusy(false);
    }
  }

  async function remove(member: GroupMember) {
    setBusy(true);
    setError("");
    try {
      await removeGroupMember(groupId, member.id);
      setMembers((prev) => prev?.filter((m) => m.id !== member.id) ?? null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Nie udało się usunąć członka.");
    } finally {
      setBusy(false);
      setConfirmRemove(null);
    }
  }

  const visible = (members ?? []).filter((m) => m.username.includes(filter.trim().toLowerCase()));

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) dialogRef.current?.close();
      }}
      className="admin-dialog !w-[36rem]"
    >
      <div className="mb-3 flex items-center justify-between gap-2">
        <h2 className="truncate text-sm font-semibold tracking-tight text-ink">
          Członkowie — {groupName}
        </h2>
        <button
          type="button"
          onClick={() => dialogRef.current?.close()}
          disabled={busy}
          aria-label="Zamknij"
          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
        >
          <X className="size-4" />
        </button>
      </div>

      <p className="mb-3 text-xs leading-relaxed text-ink-muted">
        {isPublic
          ? "Grupa jest publiczna — widzą ją wszyscy, także osoby spoza listy. Ustaw ją jako prywatną w ustawieniach, żeby zadania widzieli tylko członkowie."
          : "Grupa jest prywatna — jej zadania widzą tylko członkowie i administratorzy."}
      </p>

      <form onSubmit={add} className="admin-form mb-3">
        <label>
          Dodaj osoby — loginy oddzielone spacją, przecinkiem lub nową linią
          <textarea
            name="usernames"
            rows={3}
            required
            spellCheck={false}
            className="font-mono text-xs"
            placeholder={"123456\n123457"}
          />
        </label>
        <div>
          <button className="btn-primary" disabled={busy}>
            {busy ? "Dodawanie…" : "Dodaj do grupy"}
          </button>
        </div>
      </form>

      {error && (
        <p role="alert" className="mb-2 text-xs text-red-700 dark:text-red-400">
          {error}
        </p>
      )}
      {summary && (
        <p role="status" className="mb-2 text-xs text-ink-soft">
          {summary}
        </p>
      )}

      {members === null ? (
        <p className="py-4 text-center text-xs text-ink-muted">Wczytywanie…</p>
      ) : members.length === 0 ? (
        <p className="py-4 text-center text-xs text-ink-muted">Grupa nie ma jeszcze członków.</p>
      ) : (
        <>
          <div className="mb-2 flex items-center justify-between gap-2">
            <span className="text-xs font-medium text-ink-soft">{members.length} osób</span>
            {members.length > 10 && (
              <input
                aria-label="Szukaj członka"
                placeholder="Szukaj…"
                value={filter}
                onChange={(e) => setFilter(e.target.value)}
                className="field !h-7 w-40 !text-xs"
              />
            )}
          </div>
          <ul className="max-h-72 divide-y divide-line overflow-y-auto rounded border border-line">
            {visible.map((m) => (
              <li key={m.id} className="flex items-center justify-between gap-2 px-3 py-1.5 text-xs">
                <span className="font-mono text-ink">
                  {m.username}
                  {m.is_admin && <span className="ml-2 text-ink-muted">(admin)</span>}
                </span>
                <button
                  type="button"
                  className="btn-ghost !h-7 !px-1.5 !text-xs"
                  disabled={busy}
                  aria-label={`Usuń ${m.username} z grupy`}
                  onBlur={() => setConfirmRemove(null)}
                  onClick={() => (confirmRemove === m.id ? void remove(m) : setConfirmRemove(m.id))}
                >
                  <Trash2 className="size-3.5" />
                  {confirmRemove === m.id && "Na pewno?"}
                </button>
              </li>
            ))}
          </ul>
        </>
      )}
    </dialog>
  );
}
