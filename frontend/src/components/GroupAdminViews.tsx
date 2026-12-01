import { Check, Lock, Search, Trash2 } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import {
  addGroupMembers,
  deleteGroup,
  listGroupMembers,
  removeGroupMember,
  updateGroup,
} from "../api";
import { DEFAULT_LANGUAGE_IDS } from "../languages";
import type {
  GroupDetail,
  GroupMember,
  GroupSummary,
  LanguageId,
} from "../types";
import { LanguagePicker } from "./LanguagePicker";

export function GroupMembersView({ group }: { group: GroupDetail }) {
  const [members, setMembers] = useState<GroupMember[] | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [summary, setSummary] = useState("");
  const [filter, setFilter] = useState("");
  const [confirmRemove, setConfirmRemove] = useState<number | null>(null);

  useEffect(() => {
    let active = true;
    setMembers(null);
    setError("");
    setSummary("");
    listGroupMembers(group.id)
      .then((list) => {
        if (active) setMembers(list);
      })
      .catch((err: Error) => {
        if (active) setError(err.message);
      });
    return () => {
      active = false;
    };
  }, [group.id]);

  async function add(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const usernames = String(new FormData(form).get("usernames"))
      .split(/[\s,;]+/)
      .filter(Boolean);
    if (usernames.length === 0) return;

    setBusy(true);
    setError("");
    setSummary("");
    try {
      const res = await addGroupMembers(group.id, usernames);
      setMembers(res.members);
      const parts = [`Dodano: ${res.added.length}.`];
      if (res.already_members.length) {
        parts.push(`Już w grupie: ${res.already_members.length}.`);
      }
      if (res.unknown.length) {
        parts.push(
          `Brak kont (załóż je w zakładce „Użytkownicy”): ${res.unknown.join(", ")}.`
        );
      }
      setSummary(parts.join(" "));
      form.reset();
      if (res.unknown.length) {
        (form.elements.namedItem("usernames") as HTMLTextAreaElement).value =
          res.unknown.join("\n");
      }
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się dodać członków."
      );
    } finally {
      setBusy(false);
    }
  }

  async function remove(member: GroupMember) {
    setBusy(true);
    setError("");
    try {
      await removeGroupMember(group.id, member.id);
      setMembers((prev) => prev?.filter((m) => m.id !== member.id) ?? null);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się usunąć członka."
      );
    } finally {
      setBusy(false);
      setConfirmRemove(null);
    }
  }

  const visible = (members ?? []).filter((m) =>
    m.username.includes(filter.trim().toLowerCase())
  );

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="space-y-1 border-b border-line pb-4">
        <div className="flex flex-wrap items-center gap-2">
          <h1 className="text-xl sm:text-2xl font-semibold tracking-tight text-ink">
            Członkowie grupy
          </h1>
          {!group.is_public && (
            <span className="inline-flex items-center gap-1 rounded border border-line bg-subtle px-2 py-0.5 text-[11px] font-medium text-ink-soft">
              <Lock className="size-3" />
              <span>Prywatna</span>
            </span>
          )}
        </div>
        <p className="text-sm text-ink-soft">
          {group.is_public
            ? "Grupa jest publiczna — widzą ją wszyscy. Zmień jej widoczność na prywatną w zakładce „Ustawienia grupy”, aby ograniczyć dostęp wyłącznie do członków."
            : "Grupa jest prywatna — jej zadania widzą tylko członkowie z poniższej listy oraz administratorzy."}
        </p>
      </header>

      <div className="grid gap-5 lg:grid-cols-[minmax(0,22rem)_1fr] lg:items-start">
        <form onSubmit={add} className="group-panel admin-form">
          <label>
            Dodaj osoby — loginy oddzielone spacją, przecinkiem lub nową linią
            <textarea
              name="usernames"
              rows={4}
              required
              spellCheck={false}
              className="font-mono text-xs"
              placeholder={"123456\n123457\njan.kowalski"}
            />
          </label>
          {error && (
            <p role="alert" className="text-xs">
              {error}
            </p>
          )}
          {summary && (
            <p
              role="status"
              className="rounded-md border border-line bg-code-bg px-3 py-2 text-xs text-ink-soft"
            >
              {summary}
            </p>
          )}
          <div>
            <button className="btn-primary" disabled={busy}>
              {busy ? "Dodawanie…" : "Dodaj do grupy"}
            </button>
          </div>
        </form>

        <div className="sheet overflow-hidden">
          <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-code-bg px-4 py-2.5">
            <span className="text-xs font-semibold text-ink tabular-nums">
              Lista członków{" "}
              {members !== null && (
                <span className="font-mono font-normal text-ink-muted">
                  ({members.length})
                </span>
              )}
            </span>
            {members !== null && members.length > 5 && (
              <div className="relative">
                <Search className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted" />
                <input
                  aria-label="Szukaj członka"
                  placeholder="Szukaj loginu…"
                  value={filter}
                  onChange={(e) => setFilter(e.target.value)}
                  className="field !h-7.5 w-48 pl-8 !text-xs"
                />
              </div>
            )}
          </div>

          {members === null ? (
            <p className="px-4 py-8 text-center text-sm text-ink-muted">
              Wczytywanie…
            </p>
          ) : members.length === 0 ? (
            <p className="px-4 py-8 text-center text-sm text-ink-muted">
              Grupa nie ma jeszcze żadnych członków.
            </p>
          ) : visible.length === 0 ? (
            <p className="px-4 py-8 text-center text-sm text-ink-muted">
              Brak osób pasujących do wyszukiwania.
            </p>
          ) : (
            <ul className="divide-y divide-line">
              {visible.map((m) => (
                <li
                  key={m.id}
                  className="flex items-center justify-between gap-3 px-4 py-2.5 text-sm hover:bg-subtle/40"
                >
                  <div className="flex items-center gap-2 min-w-0">
                    <span className="truncate font-mono text-xs font-medium text-ink">
                      {m.username}
                    </span>
                    {m.is_admin && (
                      <span className="rounded border border-line bg-subtle px-1.5 py-0.5 text-[10px] font-medium text-ink-muted">
                        admin
                      </span>
                    )}
                  </div>
                  <button
                    type="button"
                    className="btn-ghost !h-7 !px-2 !text-xs hover:!text-red-700 dark:hover:!text-red-300"
                    disabled={busy}
                    aria-label={`Usuń ${m.username} z grupy`}
                    onBlur={() => setConfirmRemove(null)}
                    onClick={() =>
                      confirmRemove === m.id
                        ? void remove(m)
                        : setConfirmRemove(m.id)
                    }
                  >
                    <Trash2 className="size-3.5" />
                    <span>{confirmRemove === m.id ? "Na pewno?" : "Usuń"}</span>
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}

export function GroupSettingsView({
  group,
  onUpdated,
  onDeleted,
}: {
  group: GroupDetail;
  onUpdated: (summary: GroupSummary) => void;
  onDeleted: () => void;
}) {
  const [name, setName] = useState(group.name);
  const [description, setDescription] = useState(group.description);
  const [isPublic, setIsPublic] = useState(group.is_public);
  const [allowedLanguages, setAllowedLanguages] = useState<LanguageId[]>(() =>
    group.allowed_languages && group.allowed_languages.length > 0
      ? group.allowed_languages
      : [...DEFAULT_LANGUAGE_IDS]
  );
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [savedNotice, setSavedNotice] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    setName(group.name);
    setDescription(group.description);
    setIsPublic(group.is_public);
    setAllowedLanguages(
      group.allowed_languages && group.allowed_languages.length > 0
        ? group.allowed_languages
        : [...DEFAULT_LANGUAGE_IDS]
    );
    setConfirmDelete(false);
    setSavedNotice(false);
    setError("");
  }, [
    group.id,
    group.name,
    group.description,
    group.is_public,
    group.allowed_languages,
  ]);

  async function handleSave(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    setSavedNotice(false);
    try {
      const updated = await updateGroup(group.id, {
        name,
        description,
        is_public: isPublic,
        allowed_languages: allowedLanguages,
      });
      onUpdated(updated);
      setSavedNotice(true);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się zapisać ustawień."
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleDeleteGroup() {
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    setBusy(true);
    setError("");
    try {
      await deleteGroup(group.id);
      onDeleted();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się usunąć grupy."
      );
      setBusy(false);
    }
  }

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="space-y-1 border-b border-line pb-4">
        <h1 className="text-xl sm:text-2xl font-semibold tracking-tight text-ink">
          Ustawienia grupy
        </h1>
        <p className="text-sm text-ink-soft">
          Konfiguracja nazwy, opisu, domyślnych języków oraz widoczności grupy{" "}
          <strong className="font-medium text-ink">{group.name}</strong>.
        </p>
      </header>

      <form onSubmit={handleSave} className="sheet max-w-2xl overflow-hidden">
        <div className="admin-form p-5">
          <label>
            Nazwa grupy
            <input
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                setSavedNotice(false);
              }}
              maxLength={255}
              required
            />
          </label>

          <label>
            Opis
            <textarea
              rows={3}
              value={description}
              onChange={(e) => {
                setDescription(e.target.value);
                setSavedNotice(false);
              }}
            />
          </label>

          <div className="grid gap-1.5 text-xs">
            <span className="font-medium text-ink-soft">
              Domyślne języki w grupie
            </span>
            <LanguagePicker
              value={allowedLanguages}
              onChange={(next) => {
                setAllowedLanguages(next);
                setSavedNotice(false);
              }}
              disabled={busy}
            />
          </div>

          <label className="!flex cursor-pointer items-center gap-2.5 rounded-md border border-line bg-code-bg/60 px-3 py-2.5 text-ink transition-colors hover:border-line-strong">
            <input
              type="checkbox"
              checked={isPublic}
              onChange={(e) => {
                setIsPublic(e.target.checked);
                setSavedNotice(false);
              }}
              className="size-3.5 accent-ink"
            />
            <span className="text-xs font-medium">
              Grupa widoczna publicznie
            </span>
          </label>

          {error && (
            <p role="alert" className="text-xs">
              {error}
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line bg-code-bg/60 px-5 py-3">
          <button
            type="button"
            disabled={busy}
            onBlur={() => setConfirmDelete(false)}
            onClick={() => void handleDeleteGroup()}
            className={
              confirmDelete
                ? "btn-danger !h-8 !px-2.5 !text-xs"
                : "btn-ghost !text-red-700 dark:!text-red-400"
            }
          >
            <Trash2 className="size-3.5" />
            <span>
              {confirmDelete ? "Potwierdź usunięcie grupy" : "Usuń grupę"}
            </span>
          </button>

          <div className="flex items-center gap-3">
            {savedNotice && (
              <span
                role="status"
                className="inline-flex items-center gap-1 text-xs font-medium text-emerald-700 dark:text-emerald-400"
              >
                <Check className="size-3.5" />
                <span>Zapisano</span>
              </span>
            )}
            <button type="submit" disabled={busy} className="btn-primary !h-8">
              {busy ? "Zapisywanie…" : "Zapisz zmiany"}
            </button>
          </div>
        </div>
      </form>
    </section>
  );
}
