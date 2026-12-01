import {
  Download,
  Eye,
  FolderPlus,
  Pencil,
  Plus,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import { BackLink } from "../components/BackLink";
import {
  createTest,
  createTestGroup,
  deleteTest,
  deleteTestGroup,
  fetchProblemTests,
  fetchTestContent,
  rejudgeProblem,
  testDownloadUrl,
  updateTest,
  updateTestGroup,
} from "../api";
import { groupLabel } from "../testGroups";
import type { AdminTest, ProblemTests, TestGroup } from "../types";

function formatBytes(n: number | null): string {
  if (n === null) return "brak pliku";
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KiB`;
  return `${(n / 1024 / 1024).toFixed(1)} MiB`;
}

/** Edytor jednego testu: `test === null` to nowy test w grupie `defaultGroup`. */
interface EditorState {
  test: AdminTest | null;
  defaultGroup: number;
}

/** Strona „Testy i grupy” zadania (`/groups/:slug/problems/:id/tests` lub `/bank/problems/:id/tests`). */
export function ProblemTestsPage({
  problemId,
  problemTitle,
  backPath,
  previewPath,
  editPath,
}: {
  problemId: number;
  problemTitle: string;
  backPath: string;
  previewPath?: string;
  editPath?: string;
}) {
  const [data, setData] = useState<ProblemTests | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [editor, setEditor] = useState<EditorState | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<number | null>(null);
  /** Id grupy testów edytowanej w miejscu (nazwa i punkty). */
  const [editingGroupId, setEditingGroupId] = useState<number | null>(null);
  const [changed, setChanged] = useState(false);
  const [notice, setNotice] = useState("");

  useEffect(() => {
    fetchProblemTests(problemId)
      .then(setData)
      .catch((err: Error) => setError(err.message));
  }, [problemId]);

  async function run(
    action: () => Promise<ProblemTests | void>,
    marksChanged = true,
  ) {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      const next = await action();
      if (next) setData(next);
      if (marksChanged) setChanged(true);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Operacja nie powiodła się.",
      );
    } finally {
      setBusy(false);
    }
  }

  function addGroup(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const fd = new FormData(form);
    void run(async () => {
      const next = await createTestGroup(problemId, {
        number: Number(fd.get("number")),
        name: String(fd.get("name") ?? ""),
        points: Number(fd.get("points") || 0),
      });
      form.reset();
      return next;
    }, false);
  }

  function saveGroup(event: FormEvent<HTMLFormElement>, groupId: number) {
    event.preventDefault();
    const fd = new FormData(event.currentTarget);
    void run(async () => {
      const next = await updateTestGroup(problemId, groupId, {
        name: String(fd.get("name") ?? ""),
        points: Number(fd.get("points") || 0),
      });
      setEditingGroupId(null);
      return next;
    }, false);
  }

  const groups = data?.groups ?? [];
  const editingGroup = groups.find((g) => g.id === editingGroupId);
  const nextGroupNumber = groups.length
    ? Math.max(...groups.map((g) => g.number)) + 1
    : 1;

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          {/* W edytorze testu „Wróć” wraca do listy testów, a nie do grupy. */}
          {editor ? (
            <BackLink onClick={() => setEditor(null)} />
          ) : (
            <BackLink to={backPath} />
          )}
          <h1 className="min-w-0 truncate text-[15px] font-semibold tracking-tight text-ink">
            {editor
              ? editor.test
                ? `Edycja testu #${editor.test.ordinal}`
                : "Nowy test"
              : "Testy i grupy"}{" "}
            <span className="font-normal text-ink-muted">· {problemTitle}</span>
          </h1>
        </div>

        {!editor && (previewPath || editPath) && (
          <div className="flex items-center gap-2">
            {previewPath && (
              <Link to={previewPath} className="btn-secondary !h-8 !text-xs">
                <Eye className="size-3.5 text-ink-muted" />
                <span>Podgląd</span>
              </Link>
            )}
            {editPath && (
              <Link to={editPath} className="btn-secondary !h-8 !text-xs">
                <Pencil className="size-3.5 text-ink-muted" />
                <span>Edytuj treść i limity</span>
              </Link>
            )}
          </div>
        )}
      </header>

      <div className="space-y-5">
        {error && (
          <p
            role="alert"
            className="rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs text-red-800 dark:text-red-300"
          >
            {error}
          </p>
        )}
        {notice && (
          <p
            role="status"
            className="rounded-md bg-code-bg px-4 py-2.5 text-xs text-ink-soft"
          >
            {notice}
          </p>
        )}
        {changed && (
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-md border border-amber-700/30 bg-amber-500/10 px-4 py-3 text-xs leading-relaxed text-amber-900 dark:text-amber-300">
            <span className="min-w-60 flex-1">
              Testy się zmieniły. Punkty starych zgłoszeń zostały przeliczone,
              ale nowe lub zmienione testy nie były na nich uruchamiane.
            </span>
            <button
              type="button"
              className="btn-secondary !h-8 !text-xs"
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  const res = await rejudgeProblem(problemId);
                  setChanged(false);
                  setNotice(
                    `Przekazano do ponownej oceny: ${res.rejudged_count}.`,
                  );
                }, false)
              }
            >
              Oceń ponownie zgłoszenia
            </button>
          </div>
        )}

        {!data ? (
          <p className="py-12 text-center text-xs text-ink-muted">
            Wczytywanie testów…
          </p>
        ) : editor ? (
          <TestEditor
            problemId={problemId}
            state={editor}
            groups={groups.map((g) => ({
              number: g.number,
              label: groupLabel(g.number, g.name),
            }))}
            busy={busy}
            onCancel={() => setEditor(null)}
            onSave={(fd) =>
              void run(async () => {
                const next = editor.test
                  ? await updateTest(problemId, editor.test.id, fd)
                  : await createTest(problemId, fd);
                setEditor(null);
                return next;
              })
            }
          />
        ) : (
          <>
            <p className="text-xs leading-relaxed text-ink-muted">
              <strong className="font-semibold text-ink-soft">
                {data.tests.length}
              </strong>{" "}
              testów w{" "}
              <strong className="font-semibold text-ink-soft">
                {groups.length}
              </strong>{" "}
              grupach. Grupa daje punkty tylko, gdy wszystkie jej testy są
              zaliczone. Nazwę i punkty grupy zmienisz przyciskiem „Nazwa i
              punkty”.
            </p>

            <div className="space-y-4">
              {groups.map((g) => {
                const tests = data.tests.filter(
                  (t) => t.group_number === g.number,
                );
                return (
                  <section
                    key={g.id}
                    className="overflow-hidden rounded-lg border border-line bg-surface"
                  >
                      <div className="flex flex-wrap items-center justify-between gap-3 bg-code-bg px-4 py-2.5">
                        <div className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1">
                          <span className="text-[13px] font-semibold text-ink">
                            {groupLabel(g.number, g.name)}
                          </span>
                          <span className="rounded-full border border-line bg-surface px-2 py-0.5 text-[11px] font-medium text-ink-soft tabular-nums">
                            {g.points} pkt
                          </span>
                          <span className="text-[11px] text-ink-muted">
                            nr {g.number} · {tests.length} testów
                          </span>
                          {tests.length === 0 && g.points > 0 && (
                            <span className="text-[11px] text-amber-700 dark:text-amber-400">
                              pusta grupa — jej punkty są nieosiągalne
                            </span>
                          )}
                        </div>
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            className="btn-ghost !h-8 !text-xs"
                            disabled={busy}
                            onClick={() => setEditingGroupId(g.id)}
                          >
                            <Pencil className="size-3.5" /> Nazwa i punkty
                          </button>
                          {tests.length === 0 && (
                            <button
                              type="button"
                              className="btn-ghost !h-8 !text-xs"
                              disabled={busy}
                              onClick={() =>
                                void run(() => deleteTestGroup(problemId, g.id), false)
                              }
                            >
                              <Trash2 className="size-3.5" /> Usuń grupę
                            </button>
                          )}
                          <button
                            type="button"
                            className="btn-secondary !h-8 !text-xs"
                            disabled={busy}
                            onClick={() =>
                              setEditor({ test: null, defaultGroup: g.number })
                            }
                          >
                            <Plus className="size-3.5" /> Dodaj test
                          </button>
                        </div>
                      </div>
                    {tests.length > 0 ? (
                      <ul className="divide-y divide-line border-t border-line">
                        {tests.map((t) => (
                          <li
                            key={t.id}
                            className="flex flex-wrap items-center gap-x-4 gap-y-1.5 px-4 py-2.5 text-xs hover:bg-subtle/35"
                          >
                            <span className="w-10 font-mono font-semibold text-ink">
                              #{t.ordinal}
                            </span>
                            <span
                              className="flex min-w-0 flex-1 items-center gap-2 text-ink-soft"
                              title={t.name}
                            >
                              <span className="truncate">{t.name}</span>
                              {t.is_sample && (
                                <span className="shrink-0 rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent">
                                  przykład
                                </span>
                              )}
                            </span>
                            <span className="font-mono text-[11px] text-ink-muted tabular-nums">
                              {formatBytes(t.input_size)} /{" "}
                              {formatBytes(t.output_size)}
                            </span>
                            <span className="flex items-center gap-1">
                              <a
                                className="btn-ghost !h-8 !px-2 !text-xs"
                                href={testDownloadUrl(problemId, t.id, "in")}
                                title="Pobierz wejście"
                              >
                                <Download className="size-3.5" />
                                in
                              </a>
                              <a
                                className="btn-ghost !h-8 !px-2 !text-xs"
                                href={testDownloadUrl(problemId, t.id, "out")}
                                title="Pobierz wyjście"
                              >
                                <Download className="size-3.5" />
                                out
                              </a>
                              <span
                                className="mx-1 h-4 w-px bg-line"
                                aria-hidden
                              />
                              <button
                                type="button"
                                className="btn-ghost !h-8 !px-2"
                                disabled={busy}
                                aria-label={`Edytuj test ${t.ordinal}`}
                                title="Edytuj"
                                onClick={() =>
                                  setEditor({
                                    test: t,
                                    defaultGroup: t.group_number,
                                  })
                                }
                              >
                                <Pencil className="size-3.5" />
                              </button>
                              <button
                                type="button"
                                className={`btn-ghost !h-8 !px-2 !text-xs ${confirmDelete === t.id ? "!text-red-700 dark:!text-red-300" : ""}`}
                                disabled={busy}
                                aria-label={`Usuń test ${t.ordinal}`}
                                title="Usuń"
                                onBlur={() => setConfirmDelete(null)}
                                onClick={() =>
                                  confirmDelete === t.id
                                    ? void run(() =>
                                        deleteTest(problemId, t.id),
                                      )
                                    : setConfirmDelete(t.id)
                                }
                              >
                                <Trash2 className="size-3.5" />
                                {confirmDelete === t.id && "Na pewno?"}
                              </button>
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : (
                      <p className="border-t border-line px-4 py-4 text-xs text-ink-muted">
                        Brak testów w tej grupie.
                      </p>
                    )}
                  </section>
                );
              })}
            </div>

            <form
              onSubmit={addGroup}
              className="admin-form rounded-lg border border-dashed border-line-strong px-4 py-4"
            >
              <div className="form-section-head">
                <h3 className="form-section-title">Nowa grupa testów</h3>
                <p className="form-section-hint">
                  Numer 0 to przykłady (zwykle 0 pkt).
                </p>
              </div>
              <div className="flex flex-wrap items-end gap-4">
                <label className="w-24">
                  Numer
                  <input
                    name="number"
                    type="number"
                    min={0}
                    max={100000}
                    required
                    defaultValue={nextGroupNumber}
                    key={nextGroupNumber}
                  />
                </label>
                <label className="min-w-48 flex-1">
                  Nazwa{" "}
                  <span className="font-normal text-ink-muted">
                    (opcjonalnie)
                  </span>
                  <input
                    name="name"
                    maxLength={100}
                    placeholder="np. n ≤ 1000"
                  />
                </label>
                <label className="w-28">
                  Punkty
                  <input
                    name="points"
                    type="number"
                    min={0}
                    max={100000}
                    defaultValue={0}
                  />
                </label>
                <button className="btn-secondary !h-[2.25rem]" disabled={busy}>
                  <FolderPlus className="size-3.5" /> Dodaj grupę
                </button>
              </div>
            </form>
          </>
        )}
      </div>

      {editingGroup && (
        <EditGroupDialog
          group={editingGroup}
          busy={busy}
          onCancel={() => setEditingGroupId(null)}
          onSubmit={(e) => saveGroup(e, editingGroup.id)}
        />
      )}
    </section>
  );
}

/** Okienko zmiany nazwy i punktów grupy testów. */
function EditGroupDialog({
  group,
  busy,
  onCancel,
  onSubmit,
}: {
  group: TestGroup;
  busy: boolean;
  onCancel: () => void;
  onSubmit: (event: FormEvent<HTMLFormElement>) => void;
}) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  useEffect(() => dialogRef.current?.showModal(), []);

  return (
    <dialog
      ref={dialogRef}
      onClose={onCancel}
      onClick={(e) => {
        if (e.target === dialogRef.current && !busy) onCancel();
      }}
      className="admin-dialog !w-[26rem]"
    >
      <form onSubmit={onSubmit} className="admin-form !gap-5">
        <div className="flex items-start justify-between gap-3">
          <div className="form-section-head">
            <h2 className="form-section-title">Nazwa i punkty</h2>
            <p className="form-section-hint">
              Grupa nr {group.number} · {group.test_count} testów. Zmiana punktów przelicza wyniki
              zgłoszeń bez ponownego uruchamiania.
            </p>
          </div>
          <button
            type="button"
            onClick={onCancel}
            disabled={busy}
            aria-label="Zamknij"
            className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-ink-muted hover:bg-subtle hover:text-ink"
          >
            <X className="size-4" />
          </button>
        </div>
        <label>
          Nazwa <span className="font-normal text-ink-muted">(opcjonalnie)</span>
          <input
            name="name"
            maxLength={100}
            defaultValue={group.name ?? ""}
            placeholder={groupLabel(group.number)}
            autoFocus
          />
        </label>
        <label>
          Punkty
          <input name="points" type="number" min={0} max={100000} required defaultValue={group.points} />
        </label>
        <div className="flex justify-end gap-2">
          <button type="button" className="btn-secondary" disabled={busy} onClick={onCancel}>
            Anuluj
          </button>
          <button className="btn-primary" disabled={busy}>
            {busy ? "Zapisywanie…" : "Zapisz"}
          </button>
        </div>
      </form>
    </dialog>
  );
}

/** Pole zawartości testu: tekst w polu albo plik. `null` w `initial` = plik za duży do edycji w przeglądarce. */
function ContentField({
  label,
  initial,
  loading,
  required,
  onChange,
}: {
  label: string;
  initial: string | null;
  loading: boolean;
  required: boolean;
  onChange: (value: Blob | null) => void;
}) {
  const [text, setText] = useState(initial ?? "");
  const [file, setFile] = useState<File | null>(null);
  useEffect(() => setText(initial ?? ""), [initial]);
  const tooLarge = !loading && initial === null && !required;

  return (
    <div className="grid content-start gap-2">
      <div className="flex items-center justify-between gap-2">
        <span className="font-medium text-ink-soft">{label}</span>
        <label className="!inline-flex cursor-pointer items-center gap-1.5 !font-medium text-xs !text-accent hover:underline">
          <Upload className="size-3.5" />
          {file ? "Zmień plik" : "Wczytaj z pliku"}
          <input
            type="file"
            aria-label={`${label} z pliku`}
            className="sr-only"
            onChange={(e) => {
              const f = e.target.files?.[0] ?? null;
              setFile(f);
              onChange(f);
            }}
          />
        </label>
      </div>
      {file ? (
        <div className="flex min-h-40 flex-col items-center justify-center gap-1.5 rounded-md border border-line bg-code-bg px-4 text-center text-xs text-ink-soft">
          <span>
            Plik <strong className="text-ink">{file.name}</strong> (
            {formatBytes(file.size)})
          </span>
          <button
            type="button"
            className="cursor-pointer text-accent hover:underline"
            onClick={() => {
              setFile(null);
              onChange(null);
            }}
          >
            Wróć do edycji tekstu
          </button>
        </div>
      ) : tooLarge ? (
        <p className="flex min-h-40 items-center rounded-md border border-line bg-code-bg px-4 text-xs leading-relaxed text-ink-muted">
          Plik jest za duży do edycji w przeglądarce (powyżej 256 KiB) albo nie
          jest tekstem — pobierz go z listy albo zastąp nowym plikiem.
        </p>
      ) : (
        <textarea
          rows={10}
          spellCheck={false}
          value={loading ? "Wczytywanie…" : text}
          disabled={loading}
          required={required && !file}
          aria-label={label}
          onChange={(e) => {
            setText(e.target.value);
            // Blob, nie string: FormData zamieniłby końce linii w polu tekstowym na CRLF.
            onChange(new Blob([e.target.value], { type: "text/plain" }));
          }}
          className="font-mono text-xs leading-relaxed"
        />
      )}
    </div>
  );
}

function TestEditor({
  problemId,
  state,
  groups,
  busy,
  onCancel,
  onSave,
}: {
  problemId: number;
  state: EditorState;
  groups: { number: number; label: string }[];
  busy: boolean;
  onCancel: () => void;
  onSave: (fd: FormData) => void;
}) {
  const isNew = state.test === null;
  const [content, setContent] = useState<{
    input: string | null;
    output: string | null;
  }>({
    input: "",
    output: "",
  });
  const [loading, setLoading] = useState(!isNew);
  const [loadError, setLoadError] = useState("");
  const [input, setInput] = useState<Blob | null>(null);
  const [output, setOutput] = useState<Blob | null>(null);

  useEffect(() => {
    if (!state.test) return;
    fetchTestContent(problemId, state.test.id)
      .then(setContent)
      .catch((err: Error) => setLoadError(err.message))
      .finally(() => setLoading(false));
  }, [problemId, state.test]);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    const fd = new FormData();
    fd.append("name", String(form.get("name") ?? ""));
    fd.append("group_number", String(form.get("group_number")));
    fd.append("is_sample", form.has("is_sample") ? "true" : "false");
    // Nowy test bez zmian w polu: pusta treść też jest poprawnym testem.
    const inputBlob = input ?? (isNew ? new Blob([""]) : null);
    const outputBlob = output ?? (isNew ? new Blob([""]) : null);
    if (inputBlob) fd.append("input", inputBlob, "input.in");
    if (outputBlob) fd.append("output", outputBlob, "output.out");
    onSave(fd);
  }

  return (
    <form onSubmit={submit} className="admin-form !gap-0">
      <section className="form-section form-section-first">
        <div className="form-section-head">
          <h3 className="form-section-title">
            Dane testu
          </h3>
          {loadError && (
            <p role="alert" className="text-xs">
              {loadError}
            </p>
          )}
        </div>
        <div className="grid gap-5 sm:grid-cols-[1fr_1fr_auto]">
          <label>
            Nazwa
            <input
              name="name"
              maxLength={100}
              defaultValue={state.test?.name ?? ""}
              placeholder="np. abc1c"
            />
          </label>
          <label>
            Grupa
            <select name="group_number" defaultValue={state.defaultGroup}>
              {groups.map((g) => (
                <option key={g.number} value={g.number}>
                  {g.number} — {g.label}
                </option>
              ))}
            </select>
          </label>
          <label className="!flex cursor-pointer items-center gap-2 self-end pb-2.5 !font-normal text-ink">
            <input
              name="is_sample"
              type="checkbox"
              className="accent-ink"
              defaultChecked={state.test?.is_sample ?? state.defaultGroup === 0}
            />
            Pokaż w treści jako przykład
          </label>
        </div>
      </section>

      <section className="form-section">
        <div className="grid gap-5 md:grid-cols-2">
          <ContentField
            label="Wejście (.in)"
            initial={content.input}
            loading={loading}
            required={false}
            onChange={setInput}
          />
          <ContentField
            label="Oczekiwane wyjście (.out)"
            initial={content.output}
            loading={loading}
            required={false}
            onChange={setOutput}
          />
        </div>
      </section>

      <div className="form-footer">
        <button
          type="button"
          className="btn-secondary"
          disabled={busy}
          onClick={onCancel}
        >
          Anuluj
        </button>
        <button className="btn-primary" disabled={busy || loading}>
          {busy ? "Zapisywanie…" : isNew ? "Dodaj test" : "Zapisz test"}
        </button>
      </div>
    </form>
  );
}
