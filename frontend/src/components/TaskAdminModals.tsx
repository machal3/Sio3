import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Check,
  GripVertical,
  Pencil,
  Plus,
  Trash2,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import {
  createGroupTaskCategory,
  deleteGroup,
  deleteGroupTaskCategory,
  renameGroupTaskCategory,
  reorderGroupTaskCategories,
  updateGroup,
} from "../api";
import type {
  DeleteGroupTaskCategoryResponse,
  GroupDetail,
  GroupSummary,
  GroupTaskCategory,
  LanguageId,
} from "../types";
import { DEFAULT_LANGUAGE_IDS } from "../languages";
import { LanguagePicker } from "./LanguagePicker";

export function DeleteCategoryModal({
  groupId,
  category,
  otherCategories,
  tasksCount,
  onClose,
  onDeleted,
}: {
  groupId: number;
  category: GroupTaskCategory;
  otherCategories: GroupTaskCategory[];
  tasksCount: number;
  onClose: () => void;
  onDeleted: (
    result: DeleteGroupTaskCategoryResponse,
    removedTasks: boolean
  ) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const defaultTarget =
    otherCategories.find((c) => c.name.toLocaleLowerCase("pl") === "ogólne")
      ?.id ?? otherCategories[0]?.id;

  const [mode, setMode] = useState<"move" | "detach">("move");
  const [targetId, setTargetId] = useState<number | undefined>(defaultTarget);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    dialogRef.current?.showModal();
  }, []);

  async function handleConfirm() {
    setBusy(true);
    setError("");
    try {
      const removeTasks = mode === "detach";
      const res = await deleteGroupTaskCategory(groupId, category.id, {
        removeTasks,
        targetCategoryId: !removeTasks ? targetId : undefined,
      });
      onDeleted(res, removeTasks);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się usunąć kategorii."
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) onClose();
      }}
      className="admin-dialog !w-[26rem]"
    >
      <div className="mb-3 flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold tracking-tight text-ink">
          Usuń kategorię „{category.name}”
        </h2>
        <button
          type="button"
          onClick={onClose}
          disabled={busy}
          aria-label="Zamknij"
          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
        >
          <X className="size-4" />
        </button>
      </div>

      <div className="space-y-3.5 text-xs text-ink-soft">
        <p>
          W tej kategorii znajduje się{" "}
          <strong className="font-semibold text-ink">{tasksCount}</strong>{" "}
          {tasksCount === 1
            ? "zadanie"
            : tasksCount >= 2 && tasksCount <= 4
            ? "zadania"
            : "zadań"}
          . Wybierz, co z nimi zrobić:
        </p>

        <div className="space-y-2">
          <label className="flex cursor-pointer items-start gap-2.5 rounded-md border border-line bg-code-bg/60 p-2.5 text-ink">
            <input
              type="radio"
              name="cat-delete-mode"
              checked={mode === "move"}
              onChange={() => setMode("move")}
              className="mt-0.5 accent-ink"
            />
            <div className="flex-1 space-y-1.5">
              <span className="block font-medium">
                Zachowaj zadania w grupie
              </span>
              {otherCategories.length > 0 ? (
                <select
                  value={targetId ?? ""}
                  disabled={mode !== "move"}
                  onChange={(e) => setTargetId(Number(e.target.value))}
                  className="field !h-7.5 w-full !text-xs"
                >
                  {otherCategories.map((c) => (
                    <option key={c.id} value={c.id}>
                      Przenieś do: {c.name}
                    </option>
                  ))}
                </select>
              ) : (
                <span className="block text-[11px] text-ink-muted">
                  Zadania trafią do kategorii domyślnej „Ogólne”.
                </span>
              )}
            </div>
          </label>

          <label className="flex cursor-pointer items-start gap-2.5 rounded-md border border-line bg-code-bg/60 p-2.5 text-ink">
            <input
              type="radio"
              name="cat-delete-mode"
              checked={mode === "detach"}
              onChange={() => setMode("detach")}
              className="mt-0.5 accent-ink"
            />
            <div>
              <span className="block font-medium">
                Odepnij te zadania z grupy
              </span>
              <span className="block text-[11px] text-ink-muted">
                Zadania i zgłoszenia pozostaną w bazie systemu.
              </span>
            </div>
          </label>
        </div>

        {error && (
          <p role="alert" className="font-medium text-red-700 dark:text-red-400">
            {error}
          </p>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="btn-secondary"
          >
            Anuluj
          </button>
          <button
            type="button"
            onClick={() => void handleConfirm()}
            disabled={busy}
            className="btn-danger"
          >
            <Trash2 className="size-3.5" />
            <span>{busy ? "Usuwanie…" : "Usuń kategorię"}</span>
          </button>
        </div>
      </div>
    </dialog>
  );
}

export function ConfirmPermanentDeleteModal({
  titles,
  busy,
  error,
  onClose,
  onConfirm,
}: {
  titles: string[];
  busy: boolean;
  error: string;
  onClose: () => void;
  onConfirm: () => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    dialogRef.current?.showModal();
  }, []);

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) onClose();
      }}
      className="admin-dialog !w-[26rem]"
    >
      <div className="mb-3 flex items-center gap-2 text-red-700 dark:text-red-400">
        <AlertTriangle className="size-4 shrink-0" />
        <h2 className="text-sm font-semibold tracking-tight text-ink">
          Trwałe usunięcie {titles.length === 1 ? "zadania" : `zadań (${titles.length})`}
        </h2>
      </div>

      <div className="space-y-3 text-xs text-ink-soft leading-relaxed">
        <p>
          Ta operacja bezpowrotnie usunie z całego systemu pliki testowe oraz{" "}
          <strong className="font-semibold text-ink">
            wszystkie zgłoszenia studentów
          </strong>{" "}
          dla:
        </p>

        <ul className="max-h-32 list-disc space-y-1 overflow-y-auto rounded-md border border-line bg-code-bg p-2.5 pl-6 text-ink">
          {titles.map((t, idx) => (
            <li key={idx} className="font-medium">
              {t}
            </li>
          ))}
        </ul>

        <p className="text-[11px] text-ink-muted">
          Jeśli chcesz jedynie ukryć zadanie w tej grupie z zachowaniem historii,
          użyj opcji <strong>Odepnij z grupy</strong>.
        </p>

        {error && (
          <p role="alert" className="font-medium text-red-700 dark:text-red-400">
            {error}
          </p>
        )}

        <div className="flex items-center justify-end gap-2 pt-1">
          <button
            type="button"
            onClick={onClose}
            disabled={busy}
            className="btn-secondary"
          >
            Anuluj
          </button>
          <button
            type="button"
            onClick={onConfirm}
            disabled={busy}
            className="btn-danger"
          >
            <Trash2 className="size-3.5" />
            <span>{busy ? "Usuwanie…" : "Usuń bezpowrotnie"}</span>
          </button>
        </div>
      </div>
    </dialog>
  );
}

export function GroupSettingsModal({
  group,
  onClose,
  onUpdated,
  onDeleted,
}: {
  group: GroupDetail;
  onClose: () => void;
  onUpdated: (summary: GroupSummary) => void;
  onDeleted: () => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [name, setName] = useState(group.name);
  const [description, setDescription] = useState(group.description);
  const [isPublic, setIsPublic] = useState(group.is_public);
  const [allowedLanguages, setAllowedLanguages] = useState<LanguageId[]>(() =>
    group.allowed_languages && group.allowed_languages.length > 0
      ? group.allowed_languages
      : [...DEFAULT_LANGUAGE_IDS]
  );
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    dialogRef.current?.showModal();
  }, []);

  async function handleSave(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      const updated = await updateGroup(group.id, {
        name,
        description,
        is_public: isPublic,
        allowed_languages: allowedLanguages,
      });
      onUpdated(updated);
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
    <dialog
      ref={dialogRef}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) onClose();
      }}
      className="admin-dialog !w-[33rem] !p-0"
    >
      <div className="flex items-center justify-between gap-2 border-b border-line px-5 py-3.5">
        <h2 className="text-sm font-semibold tracking-tight text-ink">
          Ustawienia grupy
        </h2>
        <button
          type="button"
          onClick={onClose}
          disabled={busy}
          aria-label="Zamknij"
          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted transition-colors hover:bg-subtle hover:text-ink"
        >
          <X className="size-4" />
        </button>
      </div>

      <form onSubmit={handleSave}>
        <div className="admin-form p-5">
          <label>
            Nazwa grupy
            <input
              value={name}
              onChange={(e) => setName(e.target.value)}
              maxLength={255}
              required
            />
          </label>

          <label>
            Opis
            <textarea
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
          </label>

          <div className="grid gap-1.5 text-xs">
            <span className="font-medium text-ink-soft">
              Domyślne języki w grupie
            </span>
            <LanguagePicker
              value={allowedLanguages}
              onChange={setAllowedLanguages}
              disabled={busy}
            />
          </div>

          <label className="!flex cursor-pointer items-center gap-2.5 rounded-md border border-line bg-code-bg/60 px-3 py-2 text-ink transition-colors hover:border-line-strong">
            <input
              type="checkbox"
              checked={isPublic}
              onChange={(e) => setIsPublic(e.target.checked)}
              className="size-3.5 accent-ink"
            />
            <span className="text-xs font-medium">Grupa widoczna publicznie</span>
          </label>

          {error && <p role="alert" className="text-xs">{error}</p>}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line bg-code-bg/60 px-5 py-3">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleDeleteGroup()}
            className={
              confirmDelete
                ? "btn-danger !h-8 !px-2.5 !text-xs"
                : "btn-ghost !text-red-700 dark:!text-red-400"
            }
          >
            <Trash2 className="size-3.5" />
            <span>{confirmDelete ? "Potwierdź usunięcie grupy" : "Usuń grupę"}</span>
          </button>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={busy}
              className="btn-secondary !h-8"
            >
              Anuluj
            </button>
            <button type="submit" disabled={busy} className="btn-primary !h-8">
              {busy ? "Zapisywanie…" : "Zapisz"}
            </button>
          </div>
        </div>
      </form>
    </dialog>
  );
}

export function CategoryManagerModal({
  group,
  onClose,
  onCategoriesUpdated,
  onCategoryDeleted,
}: {
  group: GroupDetail;
  onClose: () => void;
  onCategoriesUpdated: (categories: GroupTaskCategory[]) => void;
  onCategoryDeleted: (
    deletedCategoryId: number,
    res: DeleteGroupTaskCategoryResponse,
    removedTasks: boolean
  ) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [newName, setNewName] = useState("");
  const [renamingId, setRenamingId] = useState<number | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [removingId, setRemovingId] = useState<number | null>(null);
  const [mergeTargetId, setMergeTargetId] = useState<number | undefined>();
  const [draggedId, setDraggedId] = useState<number | null>(null);
  const [dragOverId, setDragOverId] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    dialogRef.current?.showModal();
  }, []);

  const taskCounts = new Map<number, number>();
  for (const p of group.problems) {
    taskCounts.set(p.category_id, (taskCounts.get(p.category_id) ?? 0) + 1);
  }

  const canDelete = (cat: GroupTaskCategory) =>
    group.categories.length > 1 ||
    cat.name.toLocaleLowerCase("pl") !== "ogólne";

  async function handleCreate(e: FormEvent) {
    e.preventDefault();
    const trimmed = newName.trim();
    if (!trimmed) return;
    setBusy(true);
    setError("");
    try {
      const created = await createGroupTaskCategory(group.id, trimmed);
      onCategoriesUpdated([...group.categories, created]);
      setNewName("");
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się utworzyć kategorii."
      );
    } finally {
      setBusy(false);
    }
  }

  async function handleRename(catId: number) {
    const trimmed = renameValue.trim();
    const orig = group.categories.find((c) => c.id === catId);
    if (!trimmed || trimmed === orig?.name) {
      setRenamingId(null);
      return;
    }
    setBusy(true);
    setError("");
    try {
      const updated = await renameGroupTaskCategory(group.id, catId, trimmed);
      onCategoriesUpdated(
        group.categories.map((c) => (c.id === catId ? updated : c))
      );
      setRenamingId(null);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się zmienić nazwy."
      );
    } finally {
      setBusy(false);
    }
  }

  async function persistOrder(nextCategories: GroupTaskCategory[]) {
    onCategoriesUpdated(nextCategories);
    setBusy(true);
    setError("");
    try {
      const saved = await reorderGroupTaskCategories(
        group.id,
        nextCategories.map((c) => c.id)
      );
      onCategoriesUpdated(saved);
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : "Nie udało się zapisać kolejności kategorii."
      );
    } finally {
      setBusy(false);
    }
  }

  function handleStepMove(index: number, delta: -1 | 1) {
    const target = index + delta;
    if (target < 0 || target >= group.categories.length) return;
    const next = [...group.categories];
    [next[index], next[target]] = [next[target], next[index]];
    void persistOrder(next);
  }

  function handleDropOn(targetId: number) {
    if (draggedId === null || draggedId === targetId) {
      setDraggedId(null);
      setDragOverId(null);
      return;
    }
    const fromIdx = group.categories.findIndex((c) => c.id === draggedId);
    const toIdx = group.categories.findIndex((c) => c.id === targetId);
    setDraggedId(null);
    setDragOverId(null);
    if (fromIdx === -1 || toIdx === -1) return;

    const next = [...group.categories];
    const [moved] = next.splice(fromIdx, 1);
    next.splice(toIdx, 0, moved);
    void persistOrder(next);
  }

  async function handleRemove(cat: GroupTaskCategory, removeTasks: boolean, targetId?: number) {
    setBusy(true);
    setError("");
    try {
      const res = await deleteGroupTaskCategory(group.id, cat.id, {
        removeTasks,
        targetCategoryId: !removeTasks ? targetId : undefined,
      });
      setRemovingId(null);
      onCategoryDeleted(cat.id, res, removeTasks);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się usunąć kategorii."
      );
    } finally {
      setBusy(false);
    }
  }

  function startDeleteFlow(cat: GroupTaskCategory) {
    const count = taskCounts.get(cat.id) ?? 0;
    if (count === 0) {
      void handleRemove(cat, false);
      return;
    }
    const others = group.categories.filter((c) => c.id !== cat.id);
    const preferred =
      others.find((c) => c.name.toLocaleLowerCase("pl") === "ogólne")?.id ??
      others[0]?.id;
    setMergeTargetId(preferred);
    setRemovingId((prev) => (prev === cat.id ? null : cat.id));
  }

  return (
    <dialog
      ref={dialogRef}
      onClose={onClose}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) onClose();
      }}
      className="admin-dialog !w-[34rem]"
    >
      <div className="mb-4 flex items-center justify-between gap-2">
        <h2 className="text-sm font-semibold tracking-tight text-ink">
          Zarządzanie kategoriami
        </h2>
        <button
          type="button"
          onClick={onClose}
          disabled={busy}
          aria-label="Zamknij"
          className="inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
        >
          <X className="size-4" />
        </button>
      </div>

      <form onSubmit={handleCreate} className="mb-3.5 flex items-center gap-2">
        <input
          type="text"
          value={newName}
          onChange={(e) => setNewName(e.target.value)}
          placeholder="Dodaj nową kategorię…"
          maxLength={100}
          className="field flex-1"
        />
        <button
          type="submit"
          disabled={busy || !newName.trim()}
          className="btn-primary shrink-0"
        >
          <Plus className="size-3.5" />
          <span>Dodaj</span>
        </button>
      </form>

      {error && (
        <p
          role="alert"
          className="mb-3 rounded-md border border-red-700/30 bg-red-600/10 px-3 py-2 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </p>
      )}

      <ul className="max-h-96 divide-y divide-line overflow-y-auto rounded-md border border-line bg-surface">
        {group.categories.map((cat, idx) => {
          const count = taskCounts.get(cat.id) ?? 0;
          const isRenaming = renamingId === cat.id;
          const isRemoving = removingId === cat.id;
          const others = group.categories.filter((c) => c.id !== cat.id);
          const isDropTarget = dragOverId === cat.id && draggedId !== cat.id;

          return (
            <li
              key={cat.id}
              draggable={!isRenaming && !isRemoving && group.categories.length > 1}
              onDragStart={() => setDraggedId(cat.id)}
              onDragOver={(e) => {
                if (draggedId !== null) {
                  e.preventDefault();
                  setDragOverId(cat.id);
                }
              }}
              onDragLeave={() => {
                if (dragOverId === cat.id) setDragOverId(null);
              }}
              onDrop={(e) => {
                e.preventDefault();
                handleDropOn(cat.id);
              }}
              onDragEnd={() => {
                setDraggedId(null);
                setDragOverId(null);
              }}
              className={`transition-colors ${
                isDropTarget
                  ? "border-t-2 border-t-accent bg-accent-soft/40"
                  : draggedId === cat.id
                  ? "opacity-50"
                  : ""
              }`}
            >
              <div className="flex items-center gap-2 px-3 py-2.5">
                {group.categories.length > 1 && (
                  <span
                    title="Przeciągnij, aby zmienić kolejność"
                    className="cursor-grab text-ink-muted hover:text-ink active:cursor-grabbing"
                  >
                    <GripVertical className="size-3.5" />
                  </span>
                )}

                <div className="min-w-0 flex-1">
                  {isRenaming ? (
                    <div className="flex items-center gap-1.5">
                      <input
                        type="text"
                        value={renameValue}
                        onChange={(e) => setRenameValue(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter") {
                            e.preventDefault();
                            void handleRename(cat.id);
                          } else if (e.key === "Escape") {
                            setRenamingId(null);
                          }
                        }}
                        maxLength={100}
                        autoFocus
                        className="field !h-7 flex-1 !px-2 !text-xs"
                      />
                      <button
                        type="button"
                        disabled={busy || !renameValue.trim()}
                        onClick={() => void handleRename(cat.id)}
                        className="btn-primary !h-7 !px-2"
                      >
                        <Check className="size-3" />
                      </button>
                      <button
                        type="button"
                        onClick={() => setRenamingId(null)}
                        className="btn-secondary !h-7 !px-2"
                      >
                        <X className="size-3" />
                      </button>
                    </div>
                  ) : (
                    <div className="flex items-baseline gap-2">
                      <span className="truncate text-xs font-medium text-ink">
                        {cat.name}
                      </span>
                      <span className="shrink-0 font-mono text-[11px] text-ink-muted tabular-nums">
                        {count === 0
                          ? "pusta"
                          : count === 1
                          ? "1 zadanie"
                          : `${count} zadań`}
                      </span>
                    </div>
                  )}
                </div>

                {!isRenaming && (
                  <div className="flex shrink-0 items-center gap-0.5">
                    {group.categories.length > 1 && (
                      <>
                        <button
                          type="button"
                          disabled={busy || idx === 0}
                          onClick={() => handleStepMove(idx, -1)}
                          title="Przesuń wyżej"
                          aria-label={`Przesuń kategorię ${cat.name} wyżej`}
                          className="inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                        >
                          <ArrowUp className="size-3.5" />
                        </button>
                        <button
                          type="button"
                          disabled={busy || idx === group.categories.length - 1}
                          onClick={() => handleStepMove(idx, 1)}
                          title="Przesuń niżej"
                          aria-label={`Przesuń kategorię ${cat.name} niżej`}
                          className="inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted hover:bg-subtle hover:text-ink disabled:opacity-25 disabled:cursor-default"
                        >
                          <ArrowDown className="size-3.5" />
                        </button>
                      </>
                    )}

                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => {
                        setRenamingId(cat.id);
                        setRenameValue(cat.name);
                        setRemovingId(null);
                      }}
                      title="Zmień nazwę"
                      aria-label={`Zmień nazwę kategorii ${cat.name}`}
                      className="inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted hover:bg-subtle hover:text-ink"
                    >
                      <Pencil className="size-3.5" />
                    </button>

                    {canDelete(cat) && (
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => startDeleteFlow(cat)}
                        title={count > 0 ? "Scal lub usuń kategorię" : "Usuń pustą kategorię"}
                        aria-label={`Usuń kategorię ${cat.name}`}
                        className="inline-flex size-7 cursor-pointer items-center justify-center rounded text-ink-muted hover:bg-subtle hover:text-red-700 dark:hover:text-red-300"
                      >
                        <Trash2 className="size-3.5" />
                      </button>
                    )}
                  </div>
                )}
              </div>

              {isRemoving && (
                <div className="space-y-2 border-t border-line bg-code-bg px-3 py-2.5 text-xs">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="text-ink-soft">
                      Przenieś zadania ({count}) do:
                    </span>
                    {others.length > 0 ? (
                      <select
                        value={mergeTargetId ?? ""}
                        onChange={(e) => setMergeTargetId(Number(e.target.value))}
                        className="field !h-7 flex-1 !px-2 !text-xs"
                      >
                        {others.map((o) => (
                          <option key={o.id} value={o.id}>
                            {o.name}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <span className="font-medium text-ink">Ogólne</span>
                    )}
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-2 pt-0.5">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleRemove(cat, true)}
                      className="cursor-pointer text-[11px] font-medium text-red-700 hover:underline dark:text-red-400"
                    >
                      Odepnij zadania z grupy i usuń
                    </button>
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => setRemovingId(null)}
                        className="btn-secondary !h-7 !px-2 !text-xs"
                      >
                        Anuluj
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => void handleRemove(cat, false, mergeTargetId)}
                        className="btn-primary !h-7 !px-2.5 !text-xs"
                      >
                        Scal i usuń
                      </button>
                    </div>
                  </div>
                </div>
              )}
            </li>
          );
        })}
      </ul>

      <div className="mt-4 flex justify-end">
        <button
          type="button"
          onClick={onClose}
          disabled={busy}
          className="btn-secondary"
        >
          Gotowe
        </button>
      </div>
    </dialog>
  );
}
