import {
  Check,
  Copy,
  Eye,
  FolderPlus,
  Globe,
  ListChecks,
  Lock,
  Pencil,
  Plus,
  Search,
  Trash2,
  Upload,
  Users,
  X,
} from "lucide-react";
import { useCallback, useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  attachProblemToGroup,
  copyProblemToBank,
  createBankProblem,
  deleteProblemPermanently,
  fetchBankProblems,
  fetchProblemDetail,
  setProblemVisibility,
} from "../api";
import { BackLink } from "../components/BackLink";
import { ProblemLanguagePicker } from "../components/LanguagePicker";
import { MarkdownContent } from "../components/MarkdownContent";
import { ProblemStatement } from "../components/ProblemStatement";
import { ConfirmPermanentDeleteModal } from "../components/TaskAdminModals";
import { formatTimeLimit } from "../storage";
import type {
  BankProblem,
  CurrentUser,
  EvalMode,
  GroupSummary,
  LanguageId,
} from "../types";
import { useProblemDetail } from "../useProblemDetail";
import { EditProblemPage } from "./EditProblemPage";
import { ProblemTestsPage } from "./ProblemTestsPage";

type BankScope = "private" | "public" | "others";

function normalizeScope(raw: string | null): BankScope {
  if (raw === "public") return "public";
  if (raw === "others") return "others";
  return "private";
}

function bankBackUrl(scope: BankScope): string {
  return scope === "private" ? "/bank" : `/bank?tab=${scope}`;
}

function groupsCountLabel(count: number): string {
  if (count === 0) return "nieprzypisane";
  if (count === 1) return "w 1 grupie";
  return `w ${count} grupach`;
}

export function ProblemBankPage({
  user,
  groups,
  onGroupsChanged,
}: {
  user: CurrentUser;
  groups: GroupSummary[];
  onGroupsChanged?: () => void;
}) {
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const activeTab = normalizeScope(searchParams.get("tab"));

  const [problems, setProblems] = useState<BankProblem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState<{
    text: string;
    actionLabel?: string;
    actionTo?: string;
  } | null>(null);
  const [search, setSearch] = useState("");
  const [onlyMineInPublic, setOnlyMineInPublic] = useState(false);

  const [busyId, setBusyId] = useState<number | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<BankProblem | null>(null);
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [deleteError, setDeleteError] = useState("");
  const [attachTarget, setAttachTarget] = useState<BankProblem | null>(null);

  const manageableGroups = groups.filter(
    (g) => user.is_admin || g.owner_id === user.id
  );

  const reload = useCallback((signal?: AbortSignal) => {
    setLoading(true);
    setError("");
    fetchBankProblems(signal)
      .then((items) => {
        if (signal?.aborted) return;
        setProblems(items);
        setLoading(false);
      })
      .catch((err: unknown) => {
        if (signal?.aborted) return;
        setError(
          err instanceof Error ? err.message : "Nie udało się pobrać bazy zadań."
        );
        setLoading(false);
      });
  }, []);

  useEffect(() => {
    const ctrl = new AbortController();
    reload(ctrl.signal);
    return () => ctrl.abort();
  }, [reload]);

  const isMyPrivate = (p: BankProblem) =>
    !p.is_shared &&
    (p.owner_id === user.id || (user.is_admin && p.owner_id === null));
  const isOtherPrivate = (p: BankProblem) =>
    user.is_admin &&
    !p.is_shared &&
    p.owner_id !== null &&
    p.owner_id !== user.id;

  const privateProblems = problems.filter(isMyPrivate);
  const publicProblems = problems.filter((p) => p.is_shared);
  const otherPrivateProblems = problems.filter(isOtherPrivate);

  const effectiveTab: BankScope =
    activeTab === "others" && otherPrivateProblems.length === 0
      ? "private"
      : activeTab;

  const setTab = (next: BankScope) => {
    const nextParams = new URLSearchParams(searchParams);
    if (next === "private") {
      nextParams.delete("tab");
    } else {
      nextParams.set("tab", next);
    }
    setSearchParams(nextParams, { replace: true });
  };

  const hasOwnPublic = publicProblems.some((p) => p.owner_id === user.id);
  const hasForeignPublic = publicProblems.some((p) => p.owner_id !== user.id);

  const baseList =
    effectiveTab === "public"
      ? onlyMineInPublic && hasOwnPublic
        ? publicProblems.filter((p) => p.owner_id === user.id)
        : publicProblems
      : effectiveTab === "others"
      ? otherPrivateProblems
      : privateProblems;

  const q = search.trim().toLocaleLowerCase("pl");
  const visibleProblems = baseList.filter(
    (p) =>
      !q ||
      p.title.toLocaleLowerCase("pl").includes(q) ||
      p.slug.toLocaleLowerCase("pl").includes(q) ||
      `#${p.id}`.includes(q) ||
      (p.owner_username?.toLocaleLowerCase("pl").includes(q) ?? false)
  );

  async function handleToggleVisibility(problem: BankProblem) {
    setBusyId(problem.id);
    setError("");
    setNotice(null);
    try {
      const nextShared = !problem.is_shared;
      const updated = await setProblemVisibility(problem.id, nextShared);
      setProblems((prev) =>
        prev.map((item) => (item.id === updated.id ? updated : item))
      );
      setNotice({
        text: nextShared
          ? `Udostępniono „${updated.title}” w bazie publicznej.`
          : `Przeniesiono „${updated.title}” do bazy prywatnej.`,
      });
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : "Nie udało się zmienić widoczności zadania."
      );
    } finally {
      setBusyId(null);
    }
  }

  async function handleCopyToPrivate(problem: BankProblem) {
    setBusyId(problem.id);
    setError("");
    setNotice(null);
    try {
      const copy = await copyProblemToBank(problem.id);
      setProblems((prev) => [copy, ...prev]);
      setNotice({
        text: `Skopiowano „${problem.title}” do Twojej bazy prywatnej.`,
        actionLabel: "Edytuj kopię",
        actionTo: `/bank/problems/${copy.id}/edit`,
      });
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się skopiować zadania."
      );
    } finally {
      setBusyId(null);
    }
  }

  async function handleConfirmDelete() {
    if (!deleteTarget) return;
    setDeleteBusy(true);
    setDeleteError("");
    try {
      await deleteProblemPermanently(deleteTarget.id);
      const removedTitle = deleteTarget.title;
      const hadGroups = deleteTarget.group_count > 0;
      setProblems((prev) => prev.filter((p) => p.id !== deleteTarget.id));
      setDeleteTarget(null);
      setNotice({
        text: `Trwale usunięto zadanie „${removedTitle}”.`,
      });
      if (hadGroups) onGroupsChanged?.();
    } catch (err) {
      setDeleteError(
        err instanceof Error ? err.message : "Nie udało się usunąć zadania."
      );
    } finally {
      setDeleteBusy(false);
    }
  }

  const newProblemHref =
    effectiveTab === "public" ? "/bank/new?scope=public" : "/bank/new";

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-start justify-between gap-4 border-b border-line pb-4">
        <div className="min-w-0 space-y-1">
          <h1 className="text-xl sm:text-2xl font-semibold tracking-tight text-ink">
            Baza zadań
          </h1>
          <p className="max-w-2xl text-sm leading-relaxed text-ink-soft">
            Gotowe zadania do wielokrotnego wykorzystania na zajęciach — Twoja
            baza prywatna oraz wspólna baza publiczna wszystkich ćwiczeniowców i
            administratorów.
          </p>
        </div>

        <Link to={newProblemHref} className="btn-primary">
          <Plus className="size-3.5" />
          <span>Dodaj zadanie</span>
        </Link>
      </header>

      {/* Przełącznik Baza prywatna / Baza publiczna + wyszukiwarka */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div role="tablist" aria-label="Rodzaj bazy zadań" className="segmented">
            <button
              type="button"
              role="tab"
              aria-selected={effectiveTab === "private"}
              aria-pressed={effectiveTab === "private"}
              onClick={() => setTab("private")}
              className="segmented-btn"
            >
              <Lock className="size-3.5" />
              <span>Baza prywatna</span>
              <span className="font-mono text-[11px] opacity-75 tabular-nums">
                ({privateProblems.length})
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={effectiveTab === "public"}
              aria-pressed={effectiveTab === "public"}
              onClick={() => setTab("public")}
              className="segmented-btn"
            >
              <Globe className="size-3.5" />
              <span>Baza publiczna</span>
              <span className="font-mono text-[11px] opacity-75 tabular-nums">
                ({publicProblems.length})
              </span>
            </button>
            {user.is_admin && otherPrivateProblems.length > 0 && (
              <button
                type="button"
                role="tab"
                aria-selected={effectiveTab === "others"}
                aria-pressed={effectiveTab === "others"}
                onClick={() => setTab("others")}
                className="segmented-btn"
              >
                <Users className="size-3.5" />
                <span>Prywatne innych</span>
                <span className="font-mono text-[11px] opacity-75 tabular-nums">
                  ({otherPrivateProblems.length})
                </span>
              </button>
            )}
          </div>

          {effectiveTab === "public" && hasOwnPublic && hasForeignPublic && (
            <button
              type="button"
              aria-pressed={onlyMineInPublic}
              onClick={() => setOnlyMineInPublic((prev) => !prev)}
              className={`h-8 cursor-pointer rounded-md border px-2.5 text-xs font-medium transition-colors ${
                onlyMineInPublic
                  ? "border-ink bg-ink text-canvas"
                  : "border-line bg-surface text-ink-soft hover:bg-subtle hover:text-ink"
              }`}
            >
              Tylko moje
            </button>
          )}
        </div>

        <div className="relative w-full sm:w-64">
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted"
          />
          <input
            type="search"
            aria-label="Szukaj w bazie zadań"
            placeholder="Szukaj zadania…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            className="field w-full pl-8 pr-7"
          />
          {search && (
            <button
              type="button"
              aria-label="Wyczyść wyszukiwanie"
              onClick={() => setSearch("")}
              className="absolute right-2 top-1/2 -translate-y-1/2 cursor-pointer text-ink-muted hover:text-ink"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>
      </div>

      {notice && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-line bg-surface px-3.5 py-2 text-xs text-ink-soft"
        >
          <div className="flex flex-wrap items-center gap-2">
            <span>{notice.text}</span>
            {notice.actionLabel && notice.actionTo && (
              <Link
                to={notice.actionTo}
                className="font-semibold text-accent hover:underline"
              >
                {notice.actionLabel} →
              </Link>
            )}
          </div>
          <button
            type="button"
            aria-label="Ukryj komunikat"
            onClick={() => setNotice(null)}
            className="cursor-pointer text-ink-muted hover:text-ink"
          >
            <X className="size-3.5" />
          </button>
        </div>
      )}

      {error && (
        <p
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 px-3.5 py-2 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </p>
      )}

      {loading ? (
        <div className="sheet p-10 text-center text-sm text-ink-muted">
          Wczytywanie bazy zadań…
        </div>
      ) : visibleProblems.length === 0 ? (
        <div className="sheet space-y-3 p-10 text-center">
          <p className="text-sm text-ink-muted">
            {q
              ? "Brak zadań pasujących do wyszukiwania."
              : effectiveTab === "public"
              ? "W bazie publicznej nie ma jeszcze żadnych udostępnionych zadań."
              : "Twoja baza prywatna jest jeszcze pusta."}
          </p>
          {!q && (
            <div>
              <Link to={newProblemHref} className="btn-secondary">
                <Plus className="size-3.5" />
                <span>
                  {effectiveTab === "public"
                    ? "Dodaj pierwsze zadanie do bazy publicznej"
                    : "Dodaj pierwsze zadanie do bazy prywatnej"}
                </span>
              </Link>
            </div>
          )}
        </div>
      ) : (
        <ul className="sheet divide-y divide-line overflow-hidden">
          {visibleProblems.map((problem) => {
            const isBusy = busyId === problem.id;
            const fromParam =
              effectiveTab === "private" ? "" : `?from=${effectiveTab}`;
            const previewUrl = `/bank/problems/${problem.id}${fromParam}`;
            const editUrl = `/bank/problems/${problem.id}/edit${fromParam}`;
            const testsUrl = `/bank/problems/${problem.id}/tests${fromParam}`;

            return (
              <li
                key={problem.id}
                className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5 transition-colors hover:bg-subtle/40 sm:px-5"
              >
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <Link
                      to={previewUrl}
                      className="truncate text-[14px] font-medium text-ink transition-colors hover:text-accent"
                    >
                      {problem.title}
                    </Link>

                    <span className="rounded border border-line bg-subtle px-1.5 py-0.5 font-mono text-[10px] font-medium text-ink-soft">
                      {problem.eval_mode === "c_unit" ? "C17" : "I/O"}
                    </span>

                    {problem.has_custom_checker && (
                      <span className="rounded border border-line bg-subtle px-1.5 py-0.5 font-mono text-[10px] font-medium text-ink-soft">
                        testlib
                      </span>
                    )}

                    {effectiveTab !== "private" && (
                      <span
                        className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                          problem.owner_id === user.id
                            ? "border-accent/30 bg-accent-soft text-accent"
                            : "border-line bg-code-bg text-ink-muted"
                        }`}
                      >
                        {problem.owner_id === user.id
                          ? "Twoje"
                          : problem.owner_username
                          ? `autor: ${problem.owner_username}`
                          : "systemowe"}
                      </span>
                    )}

                    {effectiveTab === "private" && problem.owner_id === null && (
                      <span className="rounded border border-line bg-code-bg px-1.5 py-0.5 text-[10px] font-medium text-ink-muted">
                        systemowe
                      </span>
                    )}
                  </div>

                  <div className="flex flex-wrap items-center gap-x-2 gap-y-0.5 font-mono text-[11px] text-ink-muted tabular-nums">
                    <span>#{problem.id}</span>
                    <span>·</span>
                    <span>{formatTimeLimit(problem.time_limit_ms)}</span>
                    <span>·</span>
                    <span>{Math.round(problem.memory_limit_kb / 1024)} MB</span>
                    <span>·</span>
                    <span>{problem.test_count} testów</span>
                    <span>·</span>
                    <span>{problem.max_points} pkt</span>
                    <span>·</span>
                    <span>{groupsCountLabel(problem.group_count)}</span>
                  </div>
                </div>

                <div className="flex flex-wrap items-center gap-1.5">
                  <Link
                    to={previewUrl}
                    className="btn-secondary !h-8 !px-2.5 !text-xs"
                    title="Otwórz podgląd treści i przykładów"
                  >
                    <Eye className="size-3.5 text-ink-muted" />
                    <span>Podgląd</span>
                  </Link>

                  {problem.can_edit ? (
                    <>
                      <Link
                        to={editUrl}
                        className="btn-secondary !h-8 !px-2.5 !text-xs"
                        title="Edytuj treść, limity i punktację"
                      >
                        <Pencil className="size-3.5 text-ink-muted" />
                        <span>Edytuj</span>
                      </Link>

                      <Link
                        to={testsUrl}
                        className="btn-secondary !h-8 !px-2.5 !text-xs"
                        title="Zarządzaj testami i grupami testów"
                      >
                        <ListChecks className="size-3.5 text-ink-muted" />
                        <span>Testy</span>
                      </Link>

                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void handleToggleVisibility(problem)}
                        title={
                          problem.is_shared
                            ? "Ukryj z bazy publicznej (przenieś do prywatnej)"
                            : "Udostępnij wszystkim ćwiczeniowcom i adminom w bazie publicznej"
                        }
                        className="btn-ghost !h-8 !px-2.5 !text-xs"
                      >
                        {problem.is_shared ? (
                          <>
                            <Lock className="size-3.5" />
                            <span>Do prywatnej</span>
                          </>
                        ) : (
                          <>
                            <Globe className="size-3.5" />
                            <span>Udostępnij</span>
                          </>
                        )}
                      </button>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handleCopyToPrivate(problem)}
                      title="Utwórz własną kopię w bazie prywatnej, aby móc ją edytować"
                      className="btn-secondary !h-8 !px-2.5 !text-xs"
                    >
                      <Copy className="size-3.5 text-ink-muted" />
                      <span>{isBusy ? "Kopiowanie…" : "Kopiuj do prywatnej"}</span>
                    </button>
                  )}

                  {manageableGroups.length > 0 && (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => setAttachTarget(problem)}
                      title="Podepnij zadanie do wybranej grupy zajęciowej"
                      className="btn-ghost !h-8 !px-2.5 !text-xs"
                    >
                      <FolderPlus className="size-3.5" />
                      <span className="hidden md:inline">Do grupy</span>
                    </button>
                  )}

                  {problem.can_edit && (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => {
                        setDeleteError("");
                        setDeleteTarget(problem);
                      }}
                      title="Usuń zadanie trwale z bazy"
                      aria-label={`Usuń zadanie ${problem.title}`}
                      className="btn-ghost !h-8 !px-2 !text-xs hover:!text-red-700 dark:hover:!text-red-300"
                    >
                      <Trash2 className="size-3.5" />
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}

      {deleteTarget && (
        <ConfirmPermanentDeleteModal
          titles={[deleteTarget.title]}
          busy={deleteBusy}
          error={deleteError}
          onClose={() => setDeleteTarget(null)}
          onConfirm={() => void handleConfirmDelete()}
        />
      )}

      {attachTarget && (
        <AttachToGroupDialog
          problem={attachTarget}
          groups={manageableGroups}
          onClose={() => setAttachTarget(null)}
          onAttached={(group) => {
            setAttachTarget(null);
            setProblems((prev) =>
              prev.map((p) =>
                p.id === attachTarget.id
                  ? { ...p, group_count: p.group_count + 1 }
                  : p
              )
            );
            onGroupsChanged?.();
            setNotice({
              text: `Podpięto „${attachTarget.title}” do grupy „${group.name}”.`,
              actionLabel: "Otwórz grupę",
              actionTo: `/groups/${encodeURIComponent(group.slug)}`,
            });
          }}
          onNavigateToGroup={(slug) =>
            navigate(`/groups/${encodeURIComponent(slug)}`)
          }
        />
      )}
    </section>
  );
}

function AttachToGroupDialog({
  problem,
  groups,
  onClose,
  onAttached,
}: {
  problem: BankProblem;
  groups: GroupSummary[];
  onClose: () => void;
  onAttached: (group: GroupSummary) => void;
  onNavigateToGroup: (slug: string) => void;
}) {
  const [groupId, setGroupId] = useState<number>(groups[0]?.id ?? 0);
  const [dueDate, setDueDate] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function handleSubmit(e: FormEvent) {
    e.preventDefault();
    const target = groups.find((g) => g.id === groupId);
    if (!target) return;
    setBusy(true);
    setError("");
    try {
      await attachProblemToGroup(target.id, {
        problem_id: problem.id,
        due_date: dueDate || null,
      });
      onAttached(target);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się podpiąć zadania."
      );
      setBusy(false);
    }
  }

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="attach-dialog-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      onClick={(e) => {
        if (e.target === e.currentTarget && !busy) onClose();
      }}
    >
      <div className="w-full max-w-md rounded-lg border border-line-strong bg-surface p-5 shadow-lg">
        <div className="mb-4 flex items-center justify-between gap-2">
          <h2
            id="attach-dialog-title"
            className="text-sm font-semibold tracking-tight text-ink"
          >
            Podepnij do grupy
          </h2>
          <button
            type="button"
            disabled={busy}
            aria-label="Zamknij"
            onClick={onClose}
            className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
          >
            <X className="size-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="admin-form">
          <p className="text-xs text-ink-soft">
            Zadanie: <strong className="text-ink">{problem.title}</strong>
          </p>

          <label>
            Grupa zajęciowa
            <select
              value={groupId}
              onChange={(e) => setGroupId(Number(e.target.value))}
            >
              {groups.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                  {g.is_public ? "" : " (prywatna)"}
                </option>
              ))}
            </select>
          </label>

          <label>
            <span>
              Termin oddania{" "}
              <span className="font-normal text-ink-muted">(opcjonalnie)</span>
            </span>
            <input
              type="date"
              max="9999-12-31"
              value={dueDate}
              onChange={(e) => setDueDate(e.target.value)}
            />
          </label>

          {error && <p role="alert" className="text-xs">{error}</p>}

          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              disabled={busy}
              onClick={onClose}
              className="btn-secondary"
            >
              Anuluj
            </button>
            <button type="submit" disabled={busy} className="btn-primary">
              <Check className="size-3.5" />
              <span>{busy ? "Dodawanie…" : "Podepnij"}</span>
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}

/** Formularz tworzenia nowego zadania bezpośrednio w bazie zadań (`/bank/new`). */
export function NewBankProblemPage() {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const initialShared = searchParams.get("scope") === "public";

  const [isShared, setIsShared] = useState(initialShared);
  const [testsSource, setTestsSource] = useState<"zip" | "manual">("zip");
  const [evalMode, setEvalMode] = useState<EvalMode>("cpp_io");
  const [customLanguages, setCustomLanguages] = useState<LanguageId[] | null>(
    null
  );
  const [statementMd, setStatementMd] = useState("");
  const [starterCode, setStarterCode] = useState("");
  const [previewStatement, setPreviewStatement] = useState(false);
  const [zipName, setZipName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const targetScope: BankScope = isShared ? "public" : "private";
  const backPath = bankBackUrl(initialShared ? "public" : "private");

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    data.set("statement_md", statementMd);
    data.set("is_shared", isShared ? "true" : "false");
    if (starterCode.trim()) {
      data.set("starter_code", starterCode);
    } else {
      data.delete("starter_code");
    }
    if (testsSource === "manual") {
      data.delete("tests_zip");
    }
    if (evalMode !== "c_unit" && customLanguages && customLanguages.length > 0) {
      data.set("allowed_languages", JSON.stringify(customLanguages));
    } else {
      data.delete("allowed_languages");
    }

    setBusy(true);
    setError("");
    try {
      const created = await createBankProblem(data);
      const fromSuffix = targetScope === "private" ? "" : `?from=${targetScope}`;
      if (created.test_count === 0) {
        navigate(`/bank/problems/${created.id}/tests${fromSuffix}`);
      } else {
        navigate(bankBackUrl(targetScope));
      }
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się utworzyć zadania."
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-center gap-3">
        <BackLink to={backPath} />
        <h1 className="min-w-0 truncate text-[15px] font-semibold tracking-tight text-ink">
          Nowe zadanie w bazie
        </h1>
      </header>

      <form
        onSubmit={handleSubmit}
        className="sheet admin-form !gap-0 px-5 py-6 sm:px-6"
      >
        <section className="form-section form-section-first">
          <div className="form-section-head">
            <h2 className="form-section-title">Widoczność w bazie</h2>
            <p className="form-section-hint">
              Wybierz, czy zadanie ma trafić wyłącznie do Twojej bazy prywatnej,
              czy do wspólnej bazy publicznej prowadzących.
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-3">
            <div role="radiogroup" aria-label="Docelowa baza" className="segmented">
              <button
                type="button"
                role="radio"
                aria-checked={!isShared}
                onClick={() => setIsShared(false)}
                className="segmented-btn"
              >
                <Lock className="size-3.5" />
                <span>Baza prywatna</span>
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={isShared}
                onClick={() => setIsShared(true)}
                className="segmented-btn"
              >
                <Globe className="size-3.5" />
                <span>Baza publiczna</span>
              </button>
            </div>
            <span className="text-xs text-ink-muted">
              {isShared
                ? "Widoczne dla wszystkich ćwiczeniowców i administratorów (ukryte przed studentami dopóki nie podepniesz do grupy)."
                : "Widoczne wyłącznie dla Ciebie."}
            </span>
          </div>
        </section>

        <section className="form-section">
          <div className="form-section-head">
            <h2 className="form-section-title">Podstawowe informacje</h2>
          </div>
          <div className="grid gap-5 sm:grid-cols-[1fr_18rem]">
            <label>
              Tytuł zadania
              <input
                name="title"
                maxLength={255}
                required
                placeholder="np. Najkrótsze ścieżki"
              />
            </label>
            <label>
              Środowisko oceny
              <select
                name="eval_mode"
                value={evalMode}
                onChange={(e) => setEvalMode(e.target.value as EvalMode)}
              >
                <option value="cpp_io">Wejście / wyjście (stdin / stdout)</option>
                <option value="c_unit">C17 · testy jednostkowe (harness.c)</option>
              </select>
            </label>
          </div>
          <ProblemLanguagePicker
            evalMode={evalMode}
            value={customLanguages}
            onChange={setCustomLanguages}
            disabled={busy}
          />
        </section>

        <section className="form-section">
          <div className="flex flex-wrap items-end justify-between gap-3">
            <div className="form-section-head">
              <h2 className="form-section-title">Treść zadania</h2>
              <p className="form-section-hint">
                Markdown (nagłówki, listy, tabele, kod) oraz LaTeX:{" "}
                <code>$x^2$</code>, <code>$$…$$</code>.
              </p>
            </div>
            <div role="group" aria-label="Tryb treści" className="segmented">
              <button
                type="button"
                aria-pressed={!previewStatement}
                onClick={() => setPreviewStatement(false)}
                className="segmented-btn"
              >
                Edycja
              </button>
              <button
                type="button"
                aria-pressed={previewStatement}
                onClick={() => setPreviewStatement(true)}
                className="segmented-btn"
              >
                Podgląd
              </button>
            </div>
          </div>

          {previewStatement ? (
            <div className="min-h-48 max-h-96 overflow-y-auto rounded-md border border-line bg-surface px-5 py-4 text-[14px]">
              {statementMd.trim() ? (
                <MarkdownContent source={statementMd} />
              ) : (
                <span className="text-xs text-ink-muted">
                  Wpisz treść w zakładce Edycja, aby zobaczyć podgląd.
                </span>
              )}
            </div>
          ) : (
            <textarea
              name="statement_md"
              required
              rows={11}
              value={statementMd}
              onChange={(e) => setStatementMd(e.target.value)}
              placeholder={"## Opis\n\nDla danego $n$ wypisz…\n\n## Wejście\n\n…"}
              aria-label="Treść zadania"
              className="font-mono text-xs leading-relaxed"
            />
          )}

          <label>
            <span>
              Kod startowy / szablon{" "}
              <span className="font-normal text-ink-muted">(opcjonalnie)</span>
            </span>
            <textarea
              rows={5}
              value={starterCode}
              onChange={(e) => setStarterCode(e.target.value)}
              placeholder="Pozostaw puste, aby użyć domyślnego szablonu…"
              className="font-mono text-xs leading-relaxed"
            />
          </label>
        </section>

        <section className="form-section">
          <div className="form-section-head">
            <h2 className="form-section-title">Limity i punktacja</h2>
          </div>
          <div className="grid gap-5 sm:grid-cols-4">
            <label>
              Limit czasu (ms)
              <input
                name="time_limit_ms"
                type="number"
                required
                min={100}
                max={30000}
                defaultValue={1000}
              />
            </label>
            <label>
              Limit pamięci (MiB)
              <input
                name="memory_limit_mb"
                type="number"
                required
                min={4}
                max={2048}
                defaultValue={256}
              />
            </label>
            <label>
              Limit zgłoszeń na osobę
              <input
                name="max_submissions_per_user"
                type="number"
                min={1}
                max={1000}
                placeholder="bez limitu"
              />
            </label>
            <label>
              Maks. punktów
              <input
                name="max_score"
                type="number"
                required
                min={1}
                max={100000}
                defaultValue={100}
              />
            </label>
          </div>
        </section>

        <section className="form-section">
          <div className="flex flex-wrap items-end justify-between gap-3">
            <div className="form-section-head">
              <h2 className="form-section-title">Testy</h2>
              <p className="form-section-hint">
                Wgraj gotową paczkę albo dodaj testy ręcznie zaraz po utworzeniu
                zadania.
              </p>
            </div>
            <div role="radiogroup" aria-label="Źródło testów" className="segmented">
              {(
                [
                  ["zip", "Paczka .zip"],
                  ["manual", "Ręcznie"],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={testsSource === value}
                  onClick={() => setTestsSource(value)}
                  className="segmented-btn"
                >
                  {label}
                </button>
              ))}
            </div>
          </div>

          {testsSource === "zip" ? (
            <>
              <label className="file-drop relative !font-normal">
                <Upload className="size-5 text-ink-muted" />
                <span className="font-medium text-ink">
                  {zipName ?? "Wybierz paczkę testów (.zip)"}
                </span>
                <span className="form-hint">
                  {zipName
                    ? "Kliknij, aby zmienić plik"
                    : "maks. 64 MiB · do 1000 testów"}
                </span>
                <input
                  name="tests_zip"
                  type="file"
                  required
                  accept=".zip"
                  aria-label="Paczka testów (.zip)"
                  onChange={(e) => setZipName(e.target.files?.[0]?.name ?? null)}
                />
              </label>
              <ul className="grid gap-1.5 rounded-md bg-code-bg px-4 py-3.5 text-xs leading-relaxed text-ink-soft">
                <li>
                  Pary <code>.in</code> / <code>.out</code>, opcjonalnie{" "}
                  <code>checker.cpp</code> lub <code>harness.c</code>.
                </li>
                <li>
                  Grupy z nazw jak na OI: <code>abc1a</code>, <code>abc1b</code>{" "}
                  → grupa 1; <code>abc2a</code> → grupa 2; <code>abc0</code> lub{" "}
                  <code>abc1ocen</code> → przykłady (0 pkt).
                </li>
                <li>
                  Paczka <code>1.in</code>, <code>2.in</code>… daje jedną grupę
                  na test. Punkty dzielą się równo — zmienisz je później w
                  edycji zadania.
                </li>
              </ul>
            </>
          ) : (
            <p className="rounded-md bg-code-bg px-4 py-3.5 text-xs leading-relaxed text-ink-soft">
              Zadanie powstanie bez testów, z jedną grupą na wszystkie punkty.
              Zaraz po utworzeniu otworzy się widok „Testy i grupy”, w którym
              wpiszesz lub wczytasz testy i dodasz kolejne grupy.
              {evalMode === "c_unit" &&
                " Uwaga: zadania C z harness.c wymagają paczki .zip z plikiem harness.c."}
            </p>
          )}
        </section>

        {error && (
          <p
            role="alert"
            className="mb-5 rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs"
          >
            {error}
          </p>
        )}

        <div className="form-footer">
          <button
            type="button"
            onClick={() => navigate(backPath)}
            disabled={busy}
            className="btn-secondary"
          >
            Anuluj
          </button>
          <button type="submit" disabled={busy} className="btn-primary">
            {busy ? "Zapisywanie…" : "Dodaj zadanie do bazy"}
          </button>
        </div>
      </form>
    </section>
  );
}

/** Strona podglądu zadania w bazie (`/bank/problems/:id`). */
export function BankProblemPreviewPage({
  user,
  onGroupsChanged,
}: {
  user: CurrentUser;
  onGroupsChanged?: () => void;
}) {
  const { id } = useParams();
  const problemId = Number(id);
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const fromScope = normalizeScope(searchParams.get("from"));
  const backPath = bankBackUrl(fromScope);
  const fromSuffix = fromScope === "private" ? "" : `?from=${fromScope}`;

  const { problem, error } = useProblemDetail(problemId);
  const [sharedOverride, setSharedOverride] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [actionError, setActionError] = useState("");
  const [confirmDelete, setConfirmDelete] = useState(false);

  useEffect(() => {
    setSharedOverride(null);
    setActionError("");
  }, [problemId]);

  const isShared = sharedOverride ?? problem?.is_shared ?? false;
  const canEdit =
    !!problem && (user.is_admin || problem.owner_id === user.id);

  async function handleToggleShare() {
    if (!problem) return;
    setBusy(true);
    setActionError("");
    try {
      const updated = await setProblemVisibility(problem.id, !isShared);
      setSharedOverride(updated.is_shared);
    } catch (err) {
      setActionError(
        err instanceof Error
          ? err.message
          : "Nie udało się zmienić widoczności zadania."
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleCopy() {
    if (!problem) return;
    setBusy(true);
    setActionError("");
    try {
      const copy = await copyProblemToBank(problem.id);
      navigate(`/bank/problems/${copy.id}/edit`);
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : "Nie udało się skopiować zadania."
      );
      setBusy(false);
    }
  }

  async function handleDelete() {
    if (!problem) return;
    setBusy(true);
    setActionError("");
    try {
      await deleteProblemPermanently(problem.id);
      onGroupsChanged?.();
      navigate(backPath);
    } catch (err) {
      setActionError(
        err instanceof Error ? err.message : "Nie udało się usunąć zadania."
      );
      setBusy(false);
    }
  }

  return (
    <section className="mx-auto flex w-full max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6">
      <nav
        aria-label="Akcje zadania w bazie"
        className="flex flex-wrap items-center justify-between gap-3"
      >
        <BackLink to={backPath} />

        {problem && (
          <div className="flex flex-wrap items-center gap-2">
            <span className="inline-flex h-8 items-center gap-1.5 rounded-md border border-line bg-subtle px-2.5 text-xs font-medium text-ink-soft">
              {isShared ? (
                <>
                  <Globe className="size-3.5" />
                  <span>Baza publiczna</span>
                </>
              ) : (
                <>
                  <Lock className="size-3.5" />
                  <span>Baza prywatna</span>
                </>
              )}
            </span>

            {canEdit ? (
              <>
                <Link
                  to={`/bank/problems/${problem.id}/edit${fromSuffix}`}
                  className="btn-primary !h-8"
                >
                  <Pencil className="size-3.5" />
                  <span>Edytuj treść i limity</span>
                </Link>

                <Link
                  to={`/bank/problems/${problem.id}/tests${fromSuffix}`}
                  className="btn-secondary !h-8"
                >
                  <ListChecks className="size-3.5" />
                  <span>Testy i grupy</span>
                </Link>

                <button
                  type="button"
                  disabled={busy}
                  onClick={() => void handleToggleShare()}
                  className="btn-secondary !h-8"
                >
                  {isShared ? (
                    <>
                      <Lock className="size-3.5" />
                      <span>Do prywatnej</span>
                    </>
                  ) : (
                    <>
                      <Globe className="size-3.5" />
                      <span>Udostępnij</span>
                    </>
                  )}
                </button>

                <button
                  type="button"
                  disabled={busy}
                  onClick={() => {
                    setActionError("");
                    setConfirmDelete(true);
                  }}
                  className="btn-secondary !h-8 !border-red-700/30 !text-red-700 hover:!bg-red-600/10 dark:!border-red-400/30 dark:!text-red-300"
                >
                  <Trash2 className="size-3.5" />
                  <span>Usuń</span>
                </button>
              </>
            ) : (
              <button
                type="button"
                disabled={busy}
                onClick={() => void handleCopy()}
                className="btn-primary !h-8"
              >
                <Copy className="size-3.5" />
                <span>{busy ? "Kopiowanie…" : "Kopiuj do prywatnej i edytuj"}</span>
              </button>
            )}
          </div>
        )}
      </nav>

      {actionError && (
        <p
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {actionError}
        </p>
      )}

      {error ? (
        <p
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 p-4 text-sm text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </p>
      ) : !problem ? (
        <p role="status" className="py-8 text-sm text-ink-muted">
          Ładowanie treści zadania…
        </p>
      ) : (
        <>
          <div className="sheet">
            <ProblemStatement problem={problem} />
          </div>

          {problem.starter_code.trim() && (
            <div className="sheet overflow-hidden">
              <div className="border-b border-line bg-code-bg px-5 py-2.5 text-xs font-semibold text-ink-soft">
                Kod startowy (szablon dla studentów)
              </div>
              <pre className="overflow-x-auto p-4 text-xs leading-relaxed text-ink">
                {problem.starter_code}
              </pre>
            </div>
          )}
        </>
      )}

      {confirmDelete && problem && (
        <ConfirmPermanentDeleteModal
          titles={[problem.title]}
          busy={busy}
          error={actionError}
          onClose={() => setConfirmDelete(false)}
          onConfirm={() => void handleDelete()}
        />
      )}
    </section>
  );
}

/** Strona edycji zadania otwarta bezpośrednio z bazy (`/bank/problems/:id/edit`). */
export function BankEditProblemRoute({
  onSaved,
}: {
  onSaved?: () => void;
}) {
  const { id } = useParams();
  const problemId = Number(id);
  const [searchParams] = useSearchParams();
  const fromScope = normalizeScope(searchParams.get("from"));
  const fromSuffix = fromScope === "private" ? "" : `?from=${fromScope}`;

  return (
    <EditProblemPage
      problemId={problemId}
      backPath={bankBackUrl(fromScope)}
      previewPath={`/bank/problems/${problemId}${fromSuffix}`}
      testsPath={`/bank/problems/${problemId}/tests${fromSuffix}`}
      onSaved={() => onSaved?.()}
    />
  );
}

/** Strona zarządzania testami zadania otwarta bezpośrednio z bazy (`/bank/problems/:id/tests`). */
export function BankProblemTestsRoute() {
  const { id } = useParams();
  const problemId = Number(id);
  const [searchParams] = useSearchParams();
  const fromScope = normalizeScope(searchParams.get("from"));
  const fromSuffix = fromScope === "private" ? "" : `?from=${fromScope}`;
  const [title, setTitle] = useState(`#${problemId}`);

  useEffect(() => {
    const ctrl = new AbortController();
    fetchProblemDetail(problemId, ctrl.signal)
      .then((d) => {
        if (!ctrl.signal.aborted) setTitle(d.title);
      })
      .catch(() => {});
    return () => ctrl.abort();
  }, [problemId]);

  return (
    <ProblemTestsPage
      problemId={problemId}
      problemTitle={title}
      backPath={bankBackUrl(fromScope)}
      previewPath={`/bank/problems/${problemId}${fromSuffix}`}
      editPath={`/bank/problems/${problemId}/edit${fromSuffix}`}
    />
  );
}
