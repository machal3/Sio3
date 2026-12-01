import {
  ArrowDown,
  ArrowUp,
  Calendar,
  Check,
  Send,
  FolderPlus,
  Lock,
  MoreHorizontal,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Trash2,
  Undo2,
  Unlink,
  X,
  ListChecks,
} from "lucide-react";
import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type SetStateAction,
} from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
  attachProblemToGroup,
  bulkUpdateGroupTasks,
  createGroupTaskCategory,
  deleteGroupTaskCategory,
  deleteProblemPermanently,
  detachProblemFromGroup,
  fetchGroup,
  peekGroup,
  rejudgeProblem,
  renameGroupTaskCategory,
  reorderGroupTaskCategories,
  updateGroupTask,
} from "../api";
import { addDaysIso, GroupForm } from "../components/GroupForms";
import {
  GroupMembersView,
  GroupSettingsView,
} from "../components/GroupAdminViews";
import { VerdictBadge } from "../components/VerdictBadge";
import {
  CategoryManagerModal,
  ConfirmPermanentDeleteModal,
  DeleteCategoryModal,
} from "../components/TaskAdminModals";
import { solutionPath } from "../navigation";
import { scoreBadgeMeta } from "../scoreBadge";
import {
  readProgressMap,
  setLastProblemId,
  type ThemeMode,
} from "../storage";
import type {
  CurrentUser,
  GroupDetail,
  GroupProblem,
  GroupTaskCategory,
} from "../types";
import { ProblemPage } from "./ProblemPage";
import { ProblemTestsPage } from "./ProblemTestsPage";
import { EditProblemPage } from "./EditProblemPage";
import { BackLink } from "../components/BackLink";
import { GroupRankingPage } from "./GroupRankingPage";
import { SubmissionPanel } from "./SubmissionPanel";

function submissionQuotaMeta(
  count: number,
  max?: number | null
): { label: string; title: string; classes: string } {
  if (max === null || max === undefined || max <= 0) {
    return {
      label: `${count}/∞`,
      title: `Liczba zgłoszeń: ${count} (bez limitu)`,
      classes: "border-line bg-code-bg text-ink-soft",
    };
  }

  const label = `${count}/${max}`;
  const title = `Wykorzystane zgłoszenia: ${count} z ${max}`;

  if (count >= max) {
    return {
      label,
      title,
      classes:
        "border-red-700/25 bg-red-600/10 text-red-800 dark:border-red-400/25 dark:bg-red-400/10 dark:text-red-300",
    };
  }
  if (count * 2 >= max) {
    return {
      label,
      title,
      classes:
        "border-amber-700/30 bg-amber-500/12 text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/10 dark:text-amber-300",
    };
  }
  return {
    label,
    title,
    classes:
      "border-emerald-700/25 bg-emerald-600/10 text-emerald-800 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-300",
  };
}

const layout = "mx-auto w-full max-w-6xl px-4 py-6 sm:px-6 space-y-5";
function sortCategoriesByOrder(cats: GroupTaskCategory[]) {
  return [...cats].sort(
    (a, b) =>
      (a.display_order ?? Number.MAX_SAFE_INTEGER) -
        (b.display_order ?? Number.MAX_SAFE_INTEGER) || a.id - b.id
  );
}
const calendarDate = new Intl.DateTimeFormat("sv-SE", {
  timeZone: "Europe/Warsaw",
  dateStyle: "short",
});
const displayDate = new Intl.DateTimeFormat("pl-PL", {
  timeZone: "UTC",
  day: "numeric",
  month: "short",
});

type GroupTab = "ranking" | "tasks" | "submit" | "members" | "settings" | "new-problem" | "tests" | "edit";

export function GroupRoute({
  admin,
  user,
  theme,
  tab = "tasks",
  onGroupsChanged,
}: {
  admin: boolean;
  user?: CurrentUser | null;
  theme: ThemeMode;
  tab?: GroupTab;
  onGroupsChanged?: () => void;
}) {
  const { slug = "", id } = useParams();
  return (
    <GroupPage
      key={slug}
      slug={slug}
      problemId={id}
      admin={admin}
      user={user}
      theme={theme}
      tab={tab}
      onGroupsChanged={onGroupsChanged}
    />
  );
}

function GroupPage({
  slug,
  problemId,
  admin: staff,
  user,
  theme,
  tab,
  onGroupsChanged,
}: {
  slug: string;
  problemId?: string;
  admin: boolean;
  user?: CurrentUser | null;
  theme: ThemeMode;
  tab: GroupTab;
  onGroupsChanged?: () => void;
}) {
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const groupPath = `/groups/${encodeURIComponent(slug)}`;
  const [group, setGroup] = useState<GroupDetail | null>(() => {
    const cached = peekGroup(slug);
    return cached ? { ...cached, categories: sortCategoriesByOrder(cached.categories) } : null;
  });
  const [error, setError] = useState("");
  const [categoryManagerOpen, setCategoryManagerOpen] = useState(false);

  useEffect(() => {
    const ctrl = new AbortController();
    fetchGroup(slug, ctrl.signal)
      .then((result) => {
        if (ctrl.signal.aborted) return;
        setGroup({
          ...result,
          categories: sortCategoriesByOrder(result.categories),
        });
        setError("");
      })
      .catch((err) => {
        if (!ctrl.signal.aborted) setError(err.message);
      });
    return () => ctrl.abort();
    // Odświeżenie przy zmianie zakładki: po stronach dodawania zadania i testów lista musi być aktualna.
  }, [slug, tab]);

  // Ćwiczeniowiec zarządza tylko własnymi grupami; cudze publiczne ogląda jak student.
  const admin = staff && !!group?.can_manage;

  if (!group) {
    return (
      <section className={layout}>
        <p role="status" className="text-sm text-ink-muted">
          {error || "Ładowanie…"}
        </p>
      </section>
    );
  }

  if (tab === "ranking") return <GroupRankingPage group={group} />;

  if (tab === "submit") return <SubmissionPanel group={group} theme={theme} />;

  if (tab === "members" && admin) {
    return <GroupMembersView group={group} />;
  }

  if (tab === "settings" && admin) {
    return (
      <GroupSettingsView
        group={group}
        onUpdated={(summary) => {
          setGroup(
            (curr) =>
              curr && {
                ...curr,
                name: summary.name,
                description: summary.description,
                is_public: summary.is_public,
                allowed_languages: summary.allowed_languages,
              }
          );
          onGroupsChanged?.();
        }}
        onDeleted={() => {
          onGroupsChanged?.();
          navigate("/");
        }}
      />
    );
  }

  if (tab === "new-problem" && admin) {
    const requestedCategory = Number(searchParams.get("category"));
    return (
      <section className={layout}>
        <header className="flex flex-wrap items-center gap-3">
          <BackLink to={groupPath} />
          <h1 className="min-w-0 truncate text-[15px] font-semibold tracking-tight text-ink">
            Dodaj zadanie <span className="font-normal text-ink-muted">· {group.name}</span>
          </h1>
        </header>
        <GroupForm
          kind="problem"
          groupId={group.id}
          categories={group.categories}
          groupAllowedLanguages={group.allowed_languages}
          existingProblemIds={group.problems.map((p) => p.id)}
          initialCategoryId={requestedCategory || undefined}
          onCategoryCreated={(created) => {
            setGroup(
              (curr) =>
                curr && {
                  ...curr,
                  categories: sortCategoriesByOrder([...curr.categories, created]),
                }
            );
          }}
          onCreated={(problem) => {
            onGroupsChanged?.();
            // Zadanie bez paczki .zip — od razu przechodzimy do dodawania testów.
            navigate(
              problem.test_count === 0 ? `${groupPath}/problems/${problem.id}/tests` : groupPath
            );
          }}
          onClose={() => navigate(groupPath)}
        />
      </section>
    );
  }

  if (tab === "edit" && admin && problemId) {
    const problem = group.problems.find((p) => p.id === Number(problemId));
    if (problem && problem.can_edit !== false) {
      return (
        <EditProblemPage
          problemId={problem.id}
          groupAllowedLanguages={group.allowed_languages}
          backPath={groupPath}
          previewPath={`${groupPath}/problems/${problem.id}`}
          testsPath={`${groupPath}/problems/${problem.id}/tests`}
          onSaved={() => onGroupsChanged?.()}
        />
      );
    }
  }

  if (tab === "tests" && admin && problemId) {
    const problem = group.problems.find((p) => p.id === Number(problemId));
    if (problem && problem.can_edit !== false) {
      return (
        <ProblemTestsPage
          problemId={problem.id}
          problemTitle={problem.title}
          backPath={groupPath}
          previewPath={`${groupPath}/problems/${problem.id}`}
          editPath={`${groupPath}/problems/${problem.id}/edit`}
        />
      );
    }
  }

  if (problemId) {
    if (!group.problems.some((p) => p.id === Number(problemId))) {
      return (
        <section className={layout}>
          <div>
            <BackLink to={groupPath} />
          </div>
          <p className="text-sm text-ink-soft">
            Wybrane zadanie nie należy do tej grupy.
          </p>
        </section>
      );
    }
    return <ProblemPage group={group} admin={admin} user={user} />;
  }

  const progress = readProgressMap();
  const solvedCount = group.problems.filter(
    (p) =>
      Boolean(p.user_solved) ||
      ((p.user_submission_count ?? 0) === 0 &&
        progress[String(p.id)]?.state === "solved")
  ).length;

  return (
    <section className={layout}>
      <header className="flex flex-wrap items-start justify-between gap-4 border-b border-line pb-4">
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <h1 className="text-xl sm:text-2xl font-semibold tracking-tight text-ink">
              {group.name}
            </h1>
            {!group.is_public && (
              <span className="inline-flex items-center gap-1 rounded border border-line bg-subtle px-2 py-0.5 text-[11px] font-medium text-ink-soft">
                <Lock className="size-3" />
                <span>Prywatna</span>
              </span>
            )}
          </div>
          {group.description && (
            <p className="max-w-2xl whitespace-pre-line text-sm leading-relaxed text-ink-soft">
              {group.description}
            </p>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          {!admin && group.problems.length > 0 && solvedCount > 0 && (
            <div
              className="flex items-center gap-2.5 rounded-md border border-line bg-surface px-3 py-1.5 text-xs text-ink-soft tabular-nums"
              title={`Rozwiązano ${solvedCount} z ${group.problems.length} zadań`}
            >
              <div className="h-1.5 w-14 overflow-hidden rounded-full bg-subtle">
                <div
                  className="h-full rounded-full bg-emerald-600 transition-all dark:bg-emerald-400"
                  style={{
                    width: `${Math.round(
                      (solvedCount / group.problems.length) * 100
                    )}%`,
                  }}
                />
              </div>
              <span className="font-mono font-medium text-ink">
                {solvedCount}/{group.problems.length}
              </span>
            </div>
          )}

          {admin && (
            <>
              <button
                type="button"
                className="btn-secondary"
                onClick={() => setCategoryManagerOpen(true)}
              >
                <SlidersHorizontal className="size-3.5" />
                <span>Kategorie</span>
              </button>
              <Link to={`${groupPath}/new-problem`} className="btn-primary">
                <Plus className="size-3.5" />
                <span>Dodaj zadanie</span>
              </Link>
            </>
          )}
        </div>
      </header>

      {admin && categoryManagerOpen && (
        <CategoryManagerModal
          group={group}
          onClose={() => setCategoryManagerOpen(false)}
          onCategoriesUpdated={(categories) => {
            setGroup(
              (curr) =>
                curr && {
                  ...curr,
                  categories: sortCategoriesByOrder(categories),
                }
            );
          }}
          onCategoryDeleted={(deletedId, res, removedTasks) => {
            setGroup((curr) => {
              if (!curr) return curr;
              const nextProbs = removedTasks
                ? curr.problems.filter((p) => p.category_id !== deletedId)
                : curr.problems.map((p) =>
                    p.category_id === deletedId && res.moved_to_category_id
                      ? { ...p, category_id: res.moved_to_category_id }
                      : p
                  );
              return {
                ...curr,
                categories: sortCategoriesByOrder(res.categories),
                problems: nextProbs,
              };
            });
            if (removedTasks) onGroupsChanged?.();
          }}
        />
      )}

      <GroupTasks
        group={group}
        groupPath={groupPath}
        admin={admin}
        onOpenAddTaskInCategory={(catId) => navigate(`${groupPath}/new-problem?category=${catId}`)}
        onGroupsChanged={onGroupsChanged}
        onChange={setGroup}
      />
    </section>
  );
}

interface DetachedSnapshot {
  problems: GroupProblem[];
}

function GroupTasks({
  group,
  groupPath,
  admin,
  onOpenAddTaskInCategory,
  onGroupsChanged,
  onChange,
}: {
  group: GroupDetail;
  groupPath: string;
  admin: boolean;
  onOpenAddTaskInCategory: (categoryId: number) => void;
  onGroupsChanged?: () => void;
  onChange: Dispatch<SetStateAction<GroupDetail | null>>;
}) {
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [categoryFilter, setCategoryFilter] = useState("");
  const [view, setView] = useState<"categories" | "deadlines">("categories");
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [undoSnapshot, setUndoSnapshot] = useState<DetachedSnapshot | null>(
    null
  );

  // Tworzenie i zmiana nazw kategorii w locie
  const [creatingCatInline, setCreatingCatInline] = useState(false);
  const [newCatInput, setNewCatInput] = useState("");
  const [renamingCatId, setRenamingCatId] = useState<number | null>(null);
  const [renameCatValue, setRenameCatValue] = useState("");
  const [deletingCategory, setDeletingCategory] =
    useState<GroupTaskCategory | null>(null);

  // Tworzenie kategorii bezpośrednio przy przenoszeniu zadań
  const [pendingMoveProblemIds, setPendingMoveProblemIds] = useState<
    number[] | null
  >(null);
  const [moveNewCatName, setMoveNewCatName] = useState("");

  // Akcje pojedyncze i zbiorcze na zadaniach
  const [selectedIds, setSelectedIds] = useState<Set<number>>(new Set());
  const [openMenuProblemId, setOpenMenuProblemId] = useState<number | null>(
    null
  );
  const [openDateKey, setOpenDateKey] = useState<string | null>(null);
  const [permanentDeleteIds, setPermanentDeleteIds] = useState<number[] | null>(
    null
  );
  const [deleteModalError, setDeleteModalError] = useState("");

  // Wyczyszczenie zaznaczeń po wyjściu z trybu admina
  useEffect(() => {
    if (!admin) {
      setSelectedIds(new Set());
      setOpenMenuProblemId(null);
      setOpenDateKey(null);
      setCreatingCatInline(false);
      setRenamingCatId(null);
    }
  }, [admin]);

  // Zamykanie otwartych menu po kliknięciu poza nimi lub Esc
  useEffect(() => {
    if (openMenuProblemId === null && openDateKey === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpenMenuProblemId(null);
        setOpenDateKey(null);
      }
    };
    const onPointerDown = (e: MouseEvent) => {
      const target = e.target as HTMLElement | null;
      if (!target?.closest("[data-popover-root]")) {
        setOpenMenuProblemId(null);
        setOpenDateKey(null);
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onPointerDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onPointerDown);
    };
  }, [openMenuProblemId, openDateKey]);

  async function runAction(
    fn: () => Promise<void>,
    options?: { keepUndo?: boolean }
  ) {
    setPending(true);
    setError("");
    if (!options?.keepUndo) {
      setUndoSnapshot(null);
    }
    try {
      await fn();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Operacja się nie powiodła."
      );
    } finally {
      setPending(false);
    }
  }

  function sortCategories(cats: GroupTaskCategory[]) {
    return sortCategoriesByOrder(cats);
  }

  function handleMoveCategoryOrder(categoryId: number, direction: -1 | 1) {
    const idx = group.categories.findIndex((c) => c.id === categoryId);
    const swapIdx = idx + direction;
    if (idx === -1 || swapIdx < 0 || swapIdx >= group.categories.length) return;

    const next = [...group.categories];
    [next[idx], next[swapIdx]] = [next[swapIdx], next[idx]];
    const optimistic = next.map((c, i) => ({ ...c, display_order: i + 1 }));

    onChange((curr) => (curr ? { ...curr, categories: optimistic } : curr));

    void runAction(async () => {
      const saved = await reorderGroupTaskCategories(
        group.id,
        optimistic.map((c) => c.id)
      );
      onChange(
        (curr) =>
          curr && {
            ...curr,
            categories: sortCategoriesByOrder(saved),
          }
      );
    });
  }

  function handleAddCategoryInline() {
    const trimmed = newCatInput.trim();
    if (!trimmed) {
      setCreatingCatInline(false);
      return;
    }
    void runAction(async () => {
      const created = await createGroupTaskCategory(group.id, trimmed);
      onChange(
        (curr) =>
          curr && {
            ...curr,
            categories: sortCategories([...curr.categories, created]),
          }
      );
      setNewCatInput("");
      setCreatingCatInline(false);
      setNotice(`Dodano kategorię „${created.name}”.`);
    });
  }

  function handleCreateCategoryAndMoveTasks() {
    const trimmed = moveNewCatName.trim();
    const targetIds = pendingMoveProblemIds;
    if (!trimmed || !targetIds || targetIds.length === 0) {
      setPendingMoveProblemIds(null);
      return;
    }
    void runAction(async () => {
      const created = await createGroupTaskCategory(group.id, trimmed);
      await bulkUpdateGroupTasks(group.id, {
        action: "move_category",
        problem_ids: targetIds,
        category_id: created.id,
      });
      const idSet = new Set(targetIds);
      onChange(
        (curr) =>
          curr && {
            ...curr,
            categories: sortCategories([...curr.categories, created]),
            problems: curr.problems.map((p) =>
              idSet.has(p.id) ? { ...p, category_id: created.id } : p
            ),
          }
      );
      setSelectedIds((prev) => {
        const next = new Set(prev);
        for (const id of targetIds) next.delete(id);
        return next;
      });
      setMoveNewCatName("");
      setPendingMoveProblemIds(null);
      setNotice(`Przeniesiono do nowej kategorii „${created.name}”.`);
    });
  }

  function handleRenameCategory(catId: number) {
    const trimmed = renameCatValue.trim();
    const orig = group.categories.find((c) => c.id === catId);
    if (!trimmed || trimmed === orig?.name) {
      setRenamingCatId(null);
      return;
    }
    void runAction(async () => {
      const updated = await renameGroupTaskCategory(group.id, catId, trimmed);
      onChange(
        (curr) =>
          curr && {
            ...curr,
            categories: sortCategories(
              curr.categories.map((c) => (c.id === catId ? updated : c))
            ),
          }
      );
      setRenamingCatId(null);
      setNotice(`Zmieniono nazwę kategorii na „${updated.name}”.`);
    });
  }

  function handleDeleteCategoryClick(cat: GroupTaskCategory) {
    const count = group.problems.filter((p) => p.category_id === cat.id).length;
    if (count > 0) {
      setDeletingCategory(cat);
      return;
    }
    // Pusta kategoria -> usuwamy od razu jednym kliknięciem!
    void runAction(async () => {
      const res = await deleteGroupTaskCategory(group.id, cat.id, {
        removeTasks: false,
      });
      onChange(
        (curr) =>
          curr && {
            ...curr,
            categories: sortCategories(res.categories),
          }
      );
      if (categoryFilter === String(cat.id)) {
        setCategoryFilter("");
      }
      setNotice(`Usunięto pustą kategorię „${cat.name}”.`);
    });
  }

  function handleInlineCategoryChange(
    problem: GroupProblem,
    rawValue: string
  ) {
    if (rawValue === "__new__") {
      setPendingMoveProblemIds([problem.id]);
      setMoveNewCatName("");
      return;
    }
    const nextCatId = Number(rawValue);
    if (nextCatId === problem.category_id) return;
    void runAction(async () => {
      const updated = await updateGroupTask(group.id, problem.id, {
        category_id: nextCatId,
        due_date: problem.due_date,
      });
      onChange(
        (curr) =>
          curr && {
            ...curr,
            problems: curr.problems.map((p) =>
              p.id === problem.id ? { ...p, ...updated } : p
            ),
          }
      );
    });
  }

  function handleSetDueDateForIds(ids: number[], dueDate: string | null) {
    if (ids.length === 0) return;
    setOpenDateKey(null);
    void runAction(async () => {
      await bulkUpdateGroupTasks(group.id, {
        action: "set_due_date",
        problem_ids: ids,
        due_date: dueDate,
      });
      const idSet = new Set(ids);
      onChange(
        (curr) =>
          curr && {
            ...curr,
            problems: curr.problems.map((p) =>
              idSet.has(p.id) ? { ...p, due_date: dueDate } : p
            ),
          }
      );
    });
  }

  function handleBulkMoveCategory(rawValue: string) {
    const ids = Array.from(selectedIds);
    if (ids.length === 0 || !rawValue) return;
    if (rawValue === "__new__") {
      setPendingMoveProblemIds(ids);
      setMoveNewCatName("");
      return;
    }
    const nextCatId = Number(rawValue);
    void runAction(async () => {
      await bulkUpdateGroupTasks(group.id, {
        action: "move_category",
        problem_ids: ids,
        category_id: nextCatId,
      });
      onChange(
        (curr) =>
          curr && {
            ...curr,
            problems: curr.problems.map((p) =>
              selectedIds.has(p.id) ? { ...p, category_id: nextCatId } : p
            ),
          }
      );
      const catName =
        group.categories.find((c) => c.id === nextCatId)?.name ?? "";
      setSelectedIds(new Set());
      setNotice(`Przeniesiono zadania (${ids.length}) do „${catName}”.`);
    });
  }

  function handleDetachIds(ids: number[]) {
    if (ids.length === 0) return;
    const idSet = new Set(ids);
    const removedProblems = group.problems.filter((p) => idSet.has(p.id));
    setOpenMenuProblemId(null);

    void runAction(
      async () => {
        if (ids.length === 1) {
          await detachProblemFromGroup(group.id, ids[0]);
        } else {
          await bulkUpdateGroupTasks(group.id, {
            action: "detach",
            problem_ids: ids,
          });
        }
        onChange(
          (curr) =>
            curr && {
              ...curr,
              problems: curr.problems.filter((p) => !idSet.has(p.id)),
            }
        );
        setSelectedIds((prev) => {
          const next = new Set(prev);
          for (const id of ids) next.delete(id);
          return next;
        });
        setUndoSnapshot({ problems: removedProblems });
        setNotice(
          ids.length === 1
            ? `Odpięto „${removedProblems[0]?.title}” z tej grupy.`
            : `Odpięto zadania z grupy (${ids.length}).`
        );
        onGroupsChanged?.();
      },
      { keepUndo: true }
    );
  }

  function handleUndoDetach() {
    if (!undoSnapshot || undoSnapshot.problems.length === 0) return;
    const toRestore = undoSnapshot.problems;
    setUndoSnapshot(null);

    void runAction(async () => {
      const restored: GroupProblem[] = [];
      for (const prob of toRestore) {
        const attached = await attachProblemToGroup(group.id, {
          problem_id: prob.id,
          category_id: prob.category_id,
          due_date: prob.due_date,
          display_order: prob.display_order,
        });
        restored.push(attached);
      }
      onChange((curr) => {
        if (!curr) return curr;
        const existing = new Set(curr.problems.map((p) => p.id));
        const merged = [
          ...curr.problems,
          ...restored.filter((r) => !existing.has(r.id)),
        ].sort(
          (a, b) =>
            (a.display_order ?? a.id) - (b.display_order ?? b.id) ||
            a.id - b.id
        );
        return { ...curr, problems: merged };
      });
      setNotice("Przywrócono odpięte zadania.");
      onGroupsChanged?.();
    });
  }

  async function handleConfirmPermanentDelete() {
    if (!permanentDeleteIds || permanentDeleteIds.length === 0) return;
    const ids = permanentDeleteIds;
    setPending(true);
    setDeleteModalError("");
    try {
      if (ids.length === 1) {
        await deleteProblemPermanently(ids[0]);
      } else {
        await bulkUpdateGroupTasks(group.id, {
          action: "delete_permanent",
          problem_ids: ids,
        });
      }
      const idSet = new Set(ids);
      onChange(
        (curr) =>
          curr && {
            ...curr,
            problems: curr.problems.filter((p) => !idSet.has(p.id)),
          }
      );
      setSelectedIds((prev) => {
        const next = new Set(prev);
        for (const id of ids) next.delete(id);
        return next;
      });
      setPermanentDeleteIds(null);
      setNotice(
        ids.length === 1
          ? "Trwale usunięto zadanie z systemu."
          : `Trwale usunięto zadania (${ids.length}).`
      );
      onGroupsChanged?.();
    } catch (err) {
      setDeleteModalError(
        err instanceof Error ? err.message : "Nie udało się usunąć zadań."
      );
    } finally {
      setPending(false);
    }
  }

  function handleMoveOrder(
    sectionProblems: GroupProblem[],
    index: number,
    direction: -1 | 1
  ) {
    const swapIdx = index + direction;
    if (swapIdx < 0 || swapIdx >= sectionProblems.length) return;

    const a = sectionProblems[index];
    const b = sectionProblems[swapIdx];

    // Wyznaczamy pełną listę ID grupy z zamienioną parą (a, b)
    const nextProblems = [...group.problems];
    const idxA = nextProblems.findIndex((p) => p.id === a.id);
    const idxB = nextProblems.findIndex((p) => p.id === b.id);
    if (idxA === -1 || idxB === -1) return;

    [nextProblems[idxA], nextProblems[idxB]] = [
      nextProblems[idxB],
      nextProblems[idxA],
    ];
    const orderedIds = nextProblems.map((p) => p.id);

    onChange(
      (curr) =>
        curr && {
          ...curr,
          problems: nextProblems.map((p, idx) => ({
            ...p,
            display_order: idx + 1,
          })),
        }
    );

    void runAction(async () => {
      await bulkUpdateGroupTasks(group.id, {
        action: "reorder",
        ordered_problem_ids: orderedIds,
      });
    });
  }

  const progress = readProgressMap();
  const search = query.trim().toLocaleLowerCase("pl");
  const filteredProblems = group.problems.filter(
    (problem) =>
      (!categoryFilter || categoryFilter === String(problem.category_id)) &&
      (problem.title.toLocaleLowerCase("pl").includes(search) ||
        problem.slug.includes(search) ||
        `#${problem.id}`.includes(search))
  );

  const today = calendarDate.format(new Date());
  const byCategory = new Map<number, GroupProblem[]>();
  for (const problem of filteredProblems) {
    const tasks = byCategory.get(problem.category_id) ?? [];
    tasks.push(problem);
    byCategory.set(problem.category_id, tasks);
  }

  let sections: {
    id: string | number;
    categoryObj?: GroupTaskCategory;
    title: string;
    problems: GroupProblem[];
  }[] = group.categories.map((item) => ({
    id: item.id,
    categoryObj: item,
    title: item.name,
    problems: byCategory.get(item.id) ?? [],
  }));

  if (view === "deadlines") {
    const dated = filteredProblems
      .flatMap((problem) =>
        problem.due_date ? [{ problem, date: problem.due_date }] : []
      )
      .sort((a, b) => a.date.localeCompare(b.date));
    sections = [
      {
        id: "upcoming",
        title: "Nadchodzące",
        problems: dated
          .filter((item) => item.date >= today)
          .map((item) => item.problem),
      },
      {
        id: "overdue",
        title: "Po terminie",
        problems: dated
          .filter((item) => item.date < today)
          .reverse()
          .map((item) => item.problem),
      },
      {
        id: "undated",
        title: "Bez terminu",
        problems: filteredProblems.filter((problem) => !problem.due_date),
      },
    ];
  }

  // W trybie admina (widok kategorii, bez aktywnych filtrów wyszukiwania) pokazujemy również puste kategorie, aby łatwo dodać do nich zadania lub je usunąć
  const visibleSections = sections.filter((s) => {
    if (s.problems.length > 0) return true;
    if (
      admin &&
      view === "categories" &&
      !search &&
      (!categoryFilter || categoryFilter === String(s.id)) &&
      group.categories.length > 1
    ) {
      return true;
    }
    return false;
  });

  const hideSingleDefaultHeading =
    !admin &&
    view === "categories" &&
    group.categories.length === 1 &&
    visibleSections.length === 1 &&
    visibleSections[0].title.toLocaleLowerCase("pl") === "ogólne";

  const categoryNames = new Map(
    group.categories.map((item) => [item.id, item.name])
  );

  const hasMultipleCategories = group.categories.length > 1;
  const hasAnyDeadlines = group.problems.some((p) => Boolean(p.due_date));
  const canDeleteCategory = (cat: GroupTaskCategory) =>
    group.categories.length > 1 ||
    cat.name.toLocaleLowerCase("pl") !== "ogólne";

  const toggleSelectOne = (id: number) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const toggleSelectSection = (probs: GroupProblem[]) => {
    const ids = probs.map((p) => p.id);
    const allSelected = ids.length > 0 && ids.every((id) => selectedIds.has(id));
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const id of ids) {
        if (allSelected) next.delete(id);
        else next.add(id);
      }
      return next;
    });
  };

  return (
    <>
      {/* Pasek wyszukiwania, filtrów kategorii i tworzenia kategorii w locie */}
      {(group.problems.length > 0 || admin) && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
            {group.problems.length > 0 && (
              <div className="relative w-full sm:w-56">
                <Search
                  aria-hidden="true"
                  className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted"
                />
                <input
                  aria-label="Szukaj zadania"
                  placeholder="Szukaj zadania…"
                  className="field w-full pl-8 pr-7"
                  type="search"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
                {query && (
                  <button
                    type="button"
                    aria-label="Wyczyść wyszukiwanie"
                    onClick={() => setQuery("")}
                    className="absolute right-2 top-1/2 -translate-y-1/2 cursor-pointer text-ink-muted hover:text-ink"
                  >
                    <X className="size-3.5" />
                  </button>
                )}
              </div>
            )}

            {(hasMultipleCategories || admin) && (
              <div
                role="group"
                aria-label="Kategorie"
                className="flex flex-wrap items-center gap-1"
              >
                {hasMultipleCategories && (
                  <>
                    <button
                      type="button"
                      onClick={() => setCategoryFilter("")}
                      className={`h-8 cursor-pointer rounded-md border px-2.5 text-xs font-medium transition-colors ${
                        categoryFilter === ""
                          ? "border-ink bg-ink text-canvas"
                          : "border-line bg-surface text-ink-soft hover:bg-subtle hover:text-ink"
                      }`}
                    >
                      Wszystkie
                    </button>
                    {group.categories.map((cat) => (
                      <button
                        key={cat.id}
                        type="button"
                        onClick={() =>
                          setCategoryFilter((prev) =>
                            prev === String(cat.id) ? "" : String(cat.id)
                          )
                        }
                        className={`h-8 cursor-pointer rounded-md border px-2.5 text-xs font-medium transition-colors ${
                          categoryFilter === String(cat.id)
                            ? "border-ink bg-ink text-canvas"
                            : "border-line bg-surface text-ink-soft hover:bg-subtle hover:text-ink"
                        }`}
                      >
                        {cat.name}
                      </button>
                    ))}
                  </>
                )}

                {admin &&
                  (creatingCatInline ? (
                    <div className="inline-flex items-center gap-1">
                      <input
                        type="text"
                        value={newCatInput}
                        onChange={(e) => setNewCatInput(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            handleAddCategoryInline();
                          } else if (e.key === "Escape") {
                            setCreatingCatInline(false);
                            setNewCatInput("");
                          }
                        }}
                        placeholder="Nazwa kategorii…"
                        maxLength={100}
                        autoFocus
                        className="field !h-8 w-40 !text-xs"
                      />
                      <button
                        type="button"
                        disabled={pending || !newCatInput.trim()}
                        onClick={handleAddCategoryInline}
                        title="Zapisz kategorię"
                        className="btn-primary !h-8 !px-2"
                      >
                        <Check className="size-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          setCreatingCatInline(false);
                          setNewCatInput("");
                        }}
                        title="Anuluj"
                        className="btn-secondary !h-8 !px-2"
                      >
                        <X className="size-3.5" />
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      onClick={() => setCreatingCatInline(true)}
                      className="inline-flex h-8 cursor-pointer items-center gap-1 rounded-md border border-dashed border-line-strong px-2.5 text-xs font-medium text-ink-soft transition-colors hover:border-ink hover:bg-subtle hover:text-ink"
                    >
                      <FolderPlus className="size-3.5" />
                      <span>+ Kategoria</span>
                    </button>
                  ))}
              </div>
            )}
          </div>

          {group.problems.length > 0 &&
            (hasAnyDeadlines || hasMultipleCategories || admin) && (
              <div
                role="group"
                aria-label="Sposób grupowania"
                className="inline-flex rounded-md border border-line bg-subtle/70 p-0.5 text-xs"
              >
                <button
                  type="button"
                  onClick={() => setView("categories")}
                  className={`cursor-pointer rounded px-2.5 py-1 font-medium transition-colors ${
                    view === "categories"
                      ? "bg-surface text-ink shadow-2xs"
                      : "text-ink-muted hover:text-ink"
                  }`}
                >
                  Kategorie
                </button>
                <button
                  type="button"
                  onClick={() => setView("deadlines")}
                  className={`cursor-pointer rounded px-2.5 py-1 font-medium transition-colors ${
                    view === "deadlines"
                      ? "bg-surface text-ink shadow-2xs"
                      : "text-ink-muted hover:text-ink"
                  }`}
                >
                  Terminy
                </button>
              </div>
            )}
        </div>
      )}

      {/* Pasek tworzenia nowej kategorii podczas przenoszenia zadań */}
      {admin && pendingMoveProblemIds && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-accent/35 bg-accent-soft px-3.5 py-2.5 text-xs">
          <span className="font-medium text-ink">
            Utwórz nową kategorię i przenieś zadania ({pendingMoveProblemIds.length}):
          </span>
          <div className="flex items-center gap-1.5">
            <input
              type="text"
              value={moveNewCatName}
              onChange={(e) => setMoveNewCatName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  handleCreateCategoryAndMoveTasks();
                } else if (e.key === "Escape") {
                  setPendingMoveProblemIds(null);
                }
              }}
              placeholder="Nazwa kategorii…"
              maxLength={100}
              autoFocus
              className="field !h-8 w-48 bg-surface !text-xs"
            />
            <button
              type="button"
              disabled={pending || !moveNewCatName.trim()}
              onClick={handleCreateCategoryAndMoveTasks}
              className="btn-primary !h-8 !px-3 !text-xs"
            >
              Utwórz i przenieś
            </button>
            <button
              type="button"
              onClick={() => setPendingMoveProblemIds(null)}
              className="btn-secondary !h-8 !px-2.5 !text-xs"
            >
              Anuluj
            </button>
          </div>
        </div>
      )}

      {/* Pasek akcji zbiorczych (widoczny po zaznaczeniu zadań) */}
      {admin && selectedIds.size > 0 && (
        <div className="sticky top-14 z-30 flex flex-wrap items-center justify-between gap-2.5 rounded-md border border-ink/25 bg-surface px-3.5 py-2 shadow-sm">
          <div className="flex items-center gap-2.5 text-xs">
            <span className="font-semibold text-ink tabular-nums">
              Zaznaczono: {selectedIds.size}
            </span>
            <button
              type="button"
              onClick={() => setSelectedIds(new Set())}
              className="cursor-pointer text-ink-muted hover:text-ink hover:underline"
            >
              Odznacz
            </button>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label="Przenieś zaznaczone do kategorii"
              value=""
              disabled={pending}
              onChange={(e) => handleBulkMoveCategory(e.target.value)}
              className="field !h-8 cursor-pointer !px-2.5 !text-xs font-medium"
            >
              <option value="" disabled>
                Przenieś do kategorii…
              </option>
              {group.categories.map((cat) => (
                <option key={cat.id} value={cat.id}>
                  {cat.name}
                </option>
              ))}
              <option value="__new__">+ Nowa kategoria…</option>
            </select>

            <div className="relative" data-popover-root>
              <button
                type="button"
                disabled={pending}
                onClick={() =>
                  setOpenDateKey((prev) => (prev === "bulk" ? null : "bulk"))
                }
                className="btn-secondary !h-8 !px-2.5 !text-xs"
              >
                <Calendar className="size-3.5 text-ink-muted" />
                <span>Wspólny termin</span>
              </button>
              {openDateKey === "bulk" && (
                <DateQuickPopover
                  currentDate={null}
                  onSelect={(date) =>
                    handleSetDueDateForIds(Array.from(selectedIds), date)
                  }
                />
              )}
            </div>

            <button
              type="button"
              disabled={pending}
              onClick={() => handleDetachIds(Array.from(selectedIds))}
              className="btn-secondary !h-8 !px-2.5 !text-xs"
            >
              <Unlink className="size-3.5 text-ink-muted" />
              <span>Odepnij z grupy</span>
            </button>

            <button
              type="button"
              disabled={pending}
              onClick={() => {
                setDeleteModalError("");
                setPermanentDeleteIds(Array.from(selectedIds));
              }}
              className="btn-secondary !h-8 !border-red-700/30 !px-2.5 !text-xs !text-red-700 hover:!bg-red-600/10 dark:!border-red-400/30 dark:!text-red-300"
            >
              <Trash2 className="size-3.5" />
              <span>Usuń trwale…</span>
            </button>
          </div>
        </div>
      )}

      {/* Komunikaty statusu (z opcją Cofnij po odpięciu zadań!) */}
      {notice && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-line bg-surface px-3.5 py-2 text-xs text-ink-soft"
        >
          <span>{notice}</span>
          <div className="flex items-center gap-2">
            {undoSnapshot && (
              <button
                type="button"
                disabled={pending}
                onClick={handleUndoDetach}
                className="inline-flex cursor-pointer items-center gap-1 font-semibold text-accent hover:underline"
              >
                <Undo2 className="size-3.5" />
                <span>Cofnij</span>
              </button>
            )}
            <button
              type="button"
              aria-label="Ukryj komunikat"
              onClick={() => {
                setNotice("");
                setUndoSnapshot(null);
              }}
              className="cursor-pointer text-ink-muted hover:text-ink"
            >
              <X className="size-3.5" />
            </button>
          </div>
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

      {/* Główna lista sekcji i zadań */}
      {visibleSections.length === 0 ? (
        <div className="sheet p-8 text-center text-sm text-ink-muted">
          {group.problems.length
            ? "Brak zadań spełniających kryteria wyszukiwania."
            : "W tej grupie nie opublikowano jeszcze żadnych zadań."}
        </div>
      ) : (
        <div className="space-y-6">
          {visibleSections.map((section) => {
            const catObj = section.categoryObj;
            const isRenamingThis =
              admin && catObj !== undefined && renamingCatId === catObj.id;
            const sectionAllSelected =
              admin &&
              section.problems.length > 0 &&
              section.problems.every((p) => selectedIds.has(p.id));
            const catDatePopoverKey = `cat-${section.id}`;

            return (
              <section key={section.id} className="space-y-2">
                {!hideSingleDefaultHeading && (
                  <div className="flex flex-wrap items-center justify-between gap-2 px-0.5">
                    <div className="flex items-center gap-2 min-w-0">
                      {admin && section.problems.length > 0 && (
                        <input
                          type="checkbox"
                          checked={sectionAllSelected}
                          onChange={() => toggleSelectSection(section.problems)}
                          aria-label={`Zaznacz wszystkie w sekcji ${section.title}`}
                          className="size-3.5 cursor-pointer accent-ink"
                        />
                      )}

                      {isRenamingThis ? (
                        <div className="flex items-center gap-1">
                          <input
                            type="text"
                            value={renameCatValue}
                            onChange={(e) => setRenameCatValue(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") {
                                e.preventDefault();
                                handleRenameCategory(catObj.id);
                              } else if (e.key === "Escape") {
                                setRenamingCatId(null);
                              }
                            }}
                            maxLength={100}
                            autoFocus
                            className="field !h-7 w-48 !px-2 !text-xs font-semibold"
                          />
                          <button
                            type="button"
                            disabled={pending || !renameCatValue.trim()}
                            onClick={() => handleRenameCategory(catObj.id)}
                            className="btn-primary !h-7 !px-2"
                          >
                            <Check className="size-3" />
                          </button>
                          <button
                            type="button"
                            onClick={() => setRenamingCatId(null)}
                            className="btn-secondary !h-7 !px-2"
                          >
                            <X className="size-3" />
                          </button>
                        </div>
                      ) : (
                        <>
                          <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
                            {section.title}
                          </h2>
                          <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                            ({section.problems.length})
                          </span>
                          {admin && catObj && (
                            <button
                              type="button"
                              onClick={() => {
                                setRenamingCatId(catObj.id);
                                setRenameCatValue(catObj.name);
                              }}
                              title="Zmień nazwę kategorii"
                              aria-label={`Zmień nazwę kategorii ${catObj.name}`}
                              className="inline-flex size-6 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink"
                            >
                              <Pencil className="size-3" />
                            </button>
                          )}
                        </>
                      )}
                    </div>

                    {admin && catObj && (
                      <div className="flex items-center gap-1">
                        {!search &&
                          !categoryFilter &&
                          group.categories.length > 1 && (
                            <div className="mr-0.5 flex items-center gap-0.5 border-r border-line pr-1">
                              <button
                                type="button"
                                disabled={
                                  pending ||
                                  group.categories[0]?.id === catObj.id
                                }
                                onClick={() =>
                                  handleMoveCategoryOrder(catObj.id, -1)
                                }
                                title="Przesuń kategorię wyżej"
                                aria-label={`Przesuń kategorię ${catObj.name} wyżej`}
                                className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                              >
                                <ArrowUp className="size-3.5" />
                              </button>
                              <button
                                type="button"
                                disabled={
                                  pending ||
                                  group.categories[group.categories.length - 1]
                                    ?.id === catObj.id
                                }
                                onClick={() =>
                                  handleMoveCategoryOrder(catObj.id, 1)
                                }
                                title="Przesuń kategorię niżej"
                                aria-label={`Przesuń kategorię ${catObj.name} niżej`}
                                className="inline-flex size-6.5 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                              >
                                <ArrowDown className="size-3.5" />
                              </button>
                            </div>
                          )}

                        <button
                          type="button"
                          onClick={() => onOpenAddTaskInCategory(catObj.id)}
                          className="btn-ghost !h-7 !px-2 !text-[11px]"
                        >
                          <Plus className="size-3" />
                          <span>Zadanie</span>
                        </button>

                        {section.problems.length > 0 && (
                          <div className="relative" data-popover-root>
                            <button
                              type="button"
                              onClick={() =>
                                setOpenDateKey((prev) =>
                                  prev === catDatePopoverKey
                                    ? null
                                    : catDatePopoverKey
                                )
                              }
                              className="btn-ghost !h-7 !px-2 !text-[11px]"
                              title="Ustaw wspólny termin dla całej kategorii"
                            >
                              <Calendar className="size-3" />
                              <span className="hidden sm:inline">Termin serii</span>
                            </button>
                            {openDateKey === catDatePopoverKey && (
                              <DateQuickPopover
                                currentDate={null}
                                onSelect={(date) =>
                                  handleSetDueDateForIds(
                                    section.problems.map((p) => p.id),
                                    date
                                  )
                                }
                              />
                            )}
                          </div>
                        )}

                        {canDeleteCategory(catObj) && (
                          <button
                            type="button"
                            disabled={pending}
                            onClick={() => handleDeleteCategoryClick(catObj)}
                            title="Usuń kategorię"
                            aria-label={`Usuń kategorię ${catObj.name}`}
                            className="btn-ghost !h-7 !px-2 !text-[11px] hover:!text-red-700 dark:hover:!text-red-300"
                          >
                            <Trash2 className="size-3" />
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                )}

                {section.problems.length === 0 ? (
                  <div className="sheet flex items-center justify-between px-4 py-3 text-xs text-ink-muted">
                    <span>
                      Pusta kategoria (ukryta przed studentami dopóki nie dodasz zadania).
                    </span>
                    {catObj && (
                      <button
                        type="button"
                        onClick={() => onOpenAddTaskInCategory(catObj.id)}
                        className="font-medium text-accent hover:underline cursor-pointer"
                      >
                        + Dodaj zadanie tutaj
                      </button>
                    )}
                  </div>
                ) : (
                  <ul className="sheet divide-y divide-line">
                    {section.problems.map((problem, idx) => {
                      const localEntry = progress[String(problem.id)];
                      const serverCount = problem.user_submission_count ?? 0;
                      const isSolved =
                        Boolean(problem.user_solved) ||
                        (serverCount === 0 && localEntry?.state === "solved");
                      const submissionCount =
                        serverCount > 0
                          ? serverCount
                          : localEntry?.submissionIds.length ?? 0;
                      const lastStatus = problem.user_last_status ?? null;
                      const pState = isSolved
                        ? "solved"
                        : submissionCount > 0 || localEntry?.state === "attempted"
                        ? "attempted"
                        : null;
                      const quota = submissionQuotaMeta(
                        submissionCount,
                        problem.max_submissions_per_user
                      );
                      const isInProgress =
                        lastStatus === "PENDING" ||
                        lastStatus === "QUEUED" ||
                        lastStatus === "RUNNING";
                      const resolvedScore =
                        problem.user_best_score !== null &&
                        problem.user_best_score !== undefined
                          ? problem.user_best_score
                          : isSolved
                          ? problem.max_points
                          : submissionCount > 0 && !isInProgress
                          ? 0
                          : null;
                      const scoreMeta = scoreBadgeMeta(
                        resolvedScore,
                        problem.max_points,
                        { titlePrefix: "Najlepszy wynik" }
                      );
                      const bestSubmissionId = problem.user_best_submission_id;
                      const scoreClassName = `inline-flex h-7 w-11 shrink-0 items-center justify-center rounded-md border font-mono text-xs font-semibold tabular-nums leading-none ${scoreMeta.classes}`;
                      const isOverdue =
                        Boolean(problem.due_date) && problem.due_date! < today;
                      const isChecked = selectedIds.has(problem.id);
                      const rowDateKey = `prob-${problem.id}`;
                      const isMenuOpen = openMenuProblemId === problem.id;
                      const canReorder =
                        admin && !search && !categoryFilter && view === "categories";

                      return (
                        <li
                          key={problem.id}
                          className={`relative first:rounded-t-[7px] last:rounded-b-[7px] transition-colors ${
                            isChecked
                              ? "bg-accent-soft/50"
                              : "hover:bg-subtle/40"
                          }`}
                        >
                          <div className="flex flex-wrap items-center gap-x-3 gap-y-2 px-4 py-3 sm:px-5">
                            {admin ? (
                              <input
                                type="checkbox"
                                checked={isChecked}
                                onChange={() => toggleSelectOne(problem.id)}
                                aria-label={`Zaznacz zadanie ${problem.title}`}
                                className="relative z-10 size-3.5 shrink-0 cursor-pointer accent-ink"
                              />
                            ) : bestSubmissionId != null ? (
                              <Link
                                to={`/submissions/${bestSubmissionId}`}
                                title={`${scoreMeta.title} · Otwórz zgłoszenie`}
                                aria-label={`Otwórz zgłoszenie do zadania ${problem.title}. ${scoreMeta.title}`}
                                className={`relative z-10 hover:underline ${scoreClassName}`}
                              >
                                {scoreMeta.label}
                              </Link>
                            ) : (
                              <span
                                title={scoreMeta.title}
                                className={scoreClassName}
                              >
                                {scoreMeta.label}
                              </span>
                            )}

                            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
                              <Link
                                className="font-medium text-ink transition-colors after:absolute after:inset-0 hover:text-accent"
                                to={`${groupPath}/problems/${problem.id}`}
                                onClick={() =>
                                  setLastProblemId(problem.id, group.slug)
                                }
                              >
                                {problem.title}
                              </Link>

                              {problem.eval_mode === "c_unit" && (
                                <span className="rounded border border-line bg-subtle px-1.5 py-0.5 font-mono text-[10px] font-medium text-ink-soft">
                                  C17
                                </span>
                              )}
                              {problem.has_custom_checker && (
                                <span className="rounded border border-line bg-subtle px-1.5 py-0.5 font-mono text-[10px] font-medium text-ink-soft">
                                  testlib
                                </span>
                              )}
                            </div>

                            <div className="ml-auto flex flex-wrap items-center gap-x-2.5 gap-y-1.5 text-xs tabular-nums">
                              {/* W trybie admina: bezpośredni wybór kategorii jednym kliknięciem */}
                              {admin ? (
                                <select
                                  aria-label={`Kategoria zadania ${problem.title}`}
                                  value={problem.category_id}
                                  disabled={pending}
                                  onChange={(e) =>
                                    handleInlineCategoryChange(
                                      problem,
                                      e.target.value
                                    )
                                  }
                                  className="relative z-10 h-7 max-w-36 cursor-pointer truncate rounded-md border border-line bg-code-bg px-2 text-xs font-medium text-ink-soft transition-colors hover:border-line-strong hover:text-ink focus-visible:border-accent focus-visible:outline-none"
                                >
                                  {group.categories.map((cat) => (
                                    <option key={cat.id} value={cat.id}>
                                      {cat.name}
                                    </option>
                                  ))}
                                  <option value="__new__">
                                    + Nowa kategoria…
                                  </option>
                                </select>
                              ) : (
                                view === "deadlines" &&
                                hasMultipleCategories && (
                                  <span className="text-xs text-ink-muted">
                                    {categoryNames.get(problem.category_id)}
                                  </span>
                                )
                              )}

                              {/* Termin oddania: dla admina interaktywny przycisk z szybkimi skrótami */}
                              {admin ? (
                                <div className="relative" data-popover-root>
                                  <button
                                    type="button"
                                    disabled={pending}
                                    onClick={() =>
                                      setOpenDateKey((prev) =>
                                        prev === rowDateKey ? null : rowDateKey
                                      )
                                    }
                                    className={`relative z-10 inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-md border px-2 font-mono text-xs transition-colors ${
                                      problem.due_date
                                        ? isOverdue
                                          ? "border-amber-700/30 bg-amber-500/10 text-amber-900 dark:border-amber-400/30 dark:text-amber-300"
                                          : "border-line bg-code-bg text-ink-soft hover:border-line-strong hover:text-ink"
                                        : "border-dashed border-line text-ink-muted hover:border-line-strong hover:text-ink"
                                    }`}
                                  >
                                    <Calendar className="size-3" />
                                    <span>
                                      {problem.due_date
                                        ? displayDate.format(
                                            new Date(problem.due_date)
                                          )
                                        : "Termin"}
                                    </span>
                                  </button>
                                  {openDateKey === rowDateKey && (
                                    <DateQuickPopover
                                      currentDate={problem.due_date}
                                      onSelect={(date) =>
                                        handleSetDueDateForIds(
                                          [problem.id],
                                          date
                                        )
                                      }
                                    />
                                  )}
                                </div>
                              ) : (
                                problem.due_date && (
                                  <time
                                    dateTime={problem.due_date}
                                    className={`inline-flex h-7 items-center gap-1.5 px-1 text-xs ${
                                      isOverdue
                                        ? "font-medium text-amber-800 dark:text-amber-300"
                                        : "text-ink-muted"
                                    }`}
                                  >
                                    <Calendar className="size-3 opacity-75" />
                                    <span>
                                      {isOverdue ? "po terminie · " : "do "}
                                      {displayDate.format(
                                        new Date(problem.due_date)
                                      )}
                                    </span>
                                  </time>
                                )
                              )}

                              {!admin && (
                                <>
                                  {/* Czytelny status rozwiązania bez powielania zielonych ramek */}
                                  <div className="flex min-w-22 items-center justify-end">
                                    {isSolved ? (
                                      <span className="text-xs font-medium text-emerald-700 dark:text-emerald-400">
                                        Rozwiązane
                                      </span>
                                    ) : lastStatus ? (
                                      <VerdictBadge status={lastStatus} size="sm" />
                                    ) : pState === "attempted" ? (
                                      <span className="text-xs font-medium text-amber-800 dark:text-amber-300">
                                        W toku
                                      </span>
                                    ) : (
                                      <span className="text-xs text-ink-muted/60">
                                        —
                                      </span>
                                    )}
                                  </div>

                                  {/* Licznik zgłoszeń x/y wyrównany wysokością do przycisku Wyślij */}
                                  <span
                                    title={quota.title}
                                    className={`inline-flex h-7 min-w-13 items-center justify-center rounded-md border px-2 font-mono text-xs font-medium leading-none ${quota.classes}`}
                                  >
                                    {quota.label}
                                  </span>

                                  <Link
                                    to={solutionPath(group.slug, problem.id)}
                                    onClick={() =>
                                      setLastProblemId(problem.id, group.slug)
                                    }
                                    title="Otwórz edytor rozwiązania"
                                    className="btn-primary relative z-10 !h-7 !px-2.5 !text-xs"
                                  >
                                    <Send aria-hidden="true" className="size-3.5" />
                                    <span className="hidden sm:inline">Wyślij</span>
                                  </Link>
                                </>
                              )}

                              {admin && (
                                <div className="flex items-center gap-0.5 border-l border-line pl-1.5">
                                  {canReorder && section.problems.length > 1 && (
                                    <>
                                      <button
                                        type="button"
                                        disabled={pending || idx === 0}
                                        onClick={() =>
                                          handleMoveOrder(
                                            section.problems,
                                            idx,
                                            -1
                                          )
                                        }
                                        title="Przesuń wyżej"
                                        aria-label="Przesuń wyżej"
                                        className="relative z-10 inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                                      >
                                        <ArrowUp className="size-3.5" />
                                      </button>
                                      <button
                                        type="button"
                                        disabled={
                                          pending ||
                                          idx === section.problems.length - 1
                                        }
                                        onClick={() =>
                                          handleMoveOrder(
                                            section.problems,
                                            idx,
                                            1
                                          )
                                        }
                                        title="Przesuń niżej"
                                        aria-label="Przesuń niżej"
                                        className="relative z-10 inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                                      >
                                        <ArrowDown className="size-3.5" />
                                      </button>
                                    </>
                                  )}

                                  <div className="relative" data-popover-root>
                                    <button
                                      type="button"
                                      aria-label={`Więcej opcji zadania ${problem.title}`}
                                      aria-expanded={isMenuOpen}
                                      onClick={() =>
                                        setOpenMenuProblemId((prev) =>
                                          prev === problem.id
                                            ? null
                                            : problem.id
                                        )
                                      }
                                      className="relative z-10 inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink"
                                    >
                                      <MoreHorizontal className="size-4" />
                                    </button>

                                    {isMenuOpen && (
                                      <div className="absolute right-0 top-8 z-30 w-52 overflow-hidden rounded-md border border-line bg-surface py-1 shadow-lg">
                                        {problem.can_edit !== false && (
                                          <>
                                            <button
                                              type="button"
                                              onClick={() => {
                                                setOpenMenuProblemId(null);
                                                navigate(`${groupPath}/problems/${problem.id}/edit`);
                                              }}
                                              className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-xs text-ink hover:bg-subtle"
                                            >
                                              <Pencil className="size-3.5 text-ink-muted" />
                                              <span>Edytuj treść i limity…</span>
                                            </button>

                                            <button
                                              type="button"
                                              onClick={() => {
                                                setOpenMenuProblemId(null);
                                                navigate(`${groupPath}/problems/${problem.id}/tests`);
                                              }}
                                              className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-xs text-ink hover:bg-subtle"
                                            >
                                              <ListChecks className="size-3.5 text-ink-muted" />
                                              <span>Testy i grupy…</span>
                                            </button>

                                            <button
                                              type="button"
                                              disabled={pending}
                                              onClick={() => {
                                                setOpenMenuProblemId(null);
                                                void runAction(async () => {
                                                  const res = await rejudgeProblem(
                                                    problem.id
                                                  );
                                                  setNotice(
                                                    `Przekazano do ponownej oceny: ${res.rejudged_count}.`
                                                  );
                                                });
                                              }}
                                              className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-xs text-ink hover:bg-subtle"
                                            >
                                              <RotateCcw className="size-3.5 text-ink-muted" />
                                              <span>Oceń ponownie zgłoszenia</span>
                                            </button>

                                            <div className="my-1 border-t border-line" />
                                          </>
                                        )}

                                        <button
                                          type="button"
                                          disabled={pending}
                                          onClick={() =>
                                            handleDetachIds([problem.id])
                                          }
                                          className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-xs text-ink hover:bg-subtle"
                                        >
                                          <Unlink className="size-3.5 text-ink-muted" />
                                          <span>Odepnij z tej grupy</span>
                                        </button>

                                        {problem.can_edit !== false && (
                                          <button
                                            type="button"
                                            disabled={pending}
                                            onClick={() => {
                                              setOpenMenuProblemId(null);
                                              setDeleteModalError("");
                                              setPermanentDeleteIds([problem.id]);
                                            }}
                                            className="flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left text-xs text-red-700 hover:bg-red-600/10 dark:text-red-400"
                                          >
                                            <Trash2 className="size-3.5" />
                                            <span>Usuń trwale z systemu…</span>
                                          </button>
                                        )}
                                      </div>
                                    )}
                                  </div>
                                </div>
                              )}
                            </div>
                          </div>
                        </li>
                      );
                    })}
                  </ul>
                )}
              </section>
            );
          })}
        </div>
      )}

      {/* Okno usuwania niepustej kategorii */}
      {admin && deletingCategory && (
        <DeleteCategoryModal
          groupId={group.id}
          category={deletingCategory}
          otherCategories={group.categories.filter(
            (c) => c.id !== deletingCategory.id
          )}
          tasksCount={
            group.problems.filter((p) => p.category_id === deletingCategory.id)
              .length
          }
          onClose={() => setDeletingCategory(null)}
          onDeleted={(res, removedTasks) => {
            const deletedId = deletingCategory.id;
            const deletedName = deletingCategory.name;
            setDeletingCategory(null);
            onChange((curr) => {
              if (!curr) return curr;
              const nextProbs = removedTasks
                ? curr.problems.filter((p) => p.category_id !== deletedId)
                : curr.problems.map((p) =>
                    p.category_id === deletedId && res.moved_to_category_id
                      ? { ...p, category_id: res.moved_to_category_id }
                      : p
                  );
              return {
                ...curr,
                categories: sortCategories(res.categories),
                problems: nextProbs,
              };
            });
            if (categoryFilter === String(deletedId)) {
              setCategoryFilter("");
            }
            setNotice(`Usunięto kategorię „${deletedName}”.`);
            if (removedTasks) onGroupsChanged?.();
          }}
        />
      )}

      {/* Okno potwierdzenia trwałego usunięcia zadań z systemu */}
      {admin && permanentDeleteIds && (
        <ConfirmPermanentDeleteModal
          titles={group.problems
            .filter((p) => permanentDeleteIds.includes(p.id))
            .map((p) => p.title)}
          busy={pending}
          error={deleteModalError}
          onClose={() => setPermanentDeleteIds(null)}
          onConfirm={() => void handleConfirmPermanentDelete()}
        />
      )}
    </>
  );
}

function DateQuickPopover({
  currentDate,
  onSelect,
}: {
  currentDate: string | null;
  onSelect: (date: string | null) => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);

  return (
    <div className="absolute right-0 top-8 z-30 w-56 space-y-2.5 rounded-md border border-line bg-surface p-3 shadow-lg">
      <div className="grid grid-cols-2 gap-1.5 text-[11px]">
        <button
          type="button"
          onClick={() => onSelect(addDaysIso(0))}
          className="cursor-pointer rounded border border-line bg-code-bg px-2 py-1 font-medium text-ink hover:bg-subtle"
        >
          Dziś
        </button>
        <button
          type="button"
          onClick={() => onSelect(addDaysIso(7))}
          className="cursor-pointer rounded border border-line bg-code-bg px-2 py-1 font-medium text-ink hover:bg-subtle"
        >
          Za tydzień (+7d)
        </button>
        <button
          type="button"
          onClick={() => onSelect(addDaysIso(14))}
          className="cursor-pointer rounded border border-line bg-code-bg px-2 py-1 font-medium text-ink hover:bg-subtle"
        >
          Za 2 tyg. (+14d)
        </button>
        <button
          type="button"
          onClick={() => onSelect(null)}
          className="cursor-pointer rounded border border-line bg-code-bg px-2 py-1 font-medium text-ink-soft hover:bg-subtle hover:text-ink"
        >
          Bez terminu
        </button>
      </div>

      <div className="border-t border-line pt-2">
        <label className="grid gap-1 text-[11px] font-medium text-ink-muted">
          Dokładna data
          <input
            ref={inputRef}
            type="date"
            max="9999-12-31"
            defaultValue={currentDate ?? ""}
            onChange={(e) => {
              if (e.target.value) {
                onSelect(e.target.value);
              }
            }}
            className="field !h-7.5 w-full !px-2 !text-xs"
          />
        </label>
      </div>
    </div>
  );
}
