import { Check, Eye, FolderPlus, Globe, Lock, Plus, Search, Upload } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { Link } from "react-router-dom";
import {
  attachProblemToGroup,
  createGroup,
  createGroupTaskCategory,
  fetchBankProblems,
  uploadProblem,
} from "../api";
import { formatTimeLimit } from "../storage";
import { DEFAULT_LANGUAGE_IDS } from "../languages";
import type {
  BankProblem,
  EvalMode,
  GroupProblem,
  GroupTaskCategory,
  LanguageId,
} from "../types";
import { LanguagePicker, ProblemLanguagePicker } from "./LanguagePicker";
import { MarkdownContent } from "./MarkdownContent";

function slugifyPolish(input: string): string {
  const map: Record<string, string> = {
    ą: "a",
    ć: "c",
    ę: "e",
    ł: "l",
    ń: "n",
    ó: "o",
    ś: "s",
    ź: "z",
    ż: "z",
  };
  return input
    .toLowerCase()
    .split("")
    .map((ch) => map[ch] ?? ch)
    .join("")
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 80)
    .replace(/-+$/g, "");
}

export function addDaysIso(days: number): string {
  const d = new Date();
  d.setDate(d.getDate() + days);
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

type Props =
  | { kind: "group"; onCreated: (slug: string) => void }
  | {
      kind: "problem";
      groupId: number;
      categories: GroupTaskCategory[];
      groupAllowedLanguages?: LanguageId[];
      existingProblemIds?: number[];
      initialCategoryId?: number;
      onCategoryCreated?: (category: GroupTaskCategory) => void;
      onCreated: (problem: GroupProblem) => void;
      onClose?: () => void;
    };

export function GroupForm(props: Props) {
  if (props.kind === "group") {
    return <CreateGroupForm onCreated={props.onCreated} />;
  }
  return <AddProblemPanel {...props} />;
}

function CreateGroupForm({ onCreated }: { onCreated: (slug: string) => void }) {
  const [name, setName] = useState("");
  const [slug, setSlug] = useState("");
  const [slugTouched, setSlugTouched] = useState(false);
  const [allowedLanguages, setAllowedLanguages] = useState<LanguageId[]>(
    () => [...DEFAULT_LANGUAGE_IDS]
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      onCreated((await createGroup(data)).slug);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Błąd zapisu.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={submit} className="group-panel admin-form max-w-2xl">
      <div className="grid gap-4 sm:grid-cols-2">
        <label>
          Nazwa grupy
          <input
            name="name"
            maxLength={255}
            placeholder="np. AiSD 2026 — Grupa 2"
            value={name}
            onChange={(e) => {
              const next = e.target.value;
              setName(next);
              if (!slugTouched) {
                setSlug(slugifyPolish(next));
              }
            }}
            required
          />
        </label>
        <label>
          Identyfikator URL (slug)
          <input
            name="slug"
            placeholder="aisd-2026-grupa-2"
            maxLength={100}
            pattern="[a-z0-9]+(-[a-z0-9]+)*"
            value={slug}
            onChange={(e) => {
              setSlugTouched(true);
              setSlug(e.target.value);
            }}
            required
          />
        </label>
      </div>
      <label>
        Opis (opcjonalnie)
        <textarea name="description" rows={2} />
      </label>
      <div className="grid gap-1.5 text-xs">
        <span className="font-medium text-ink-soft">
          Domyślne języki w grupie
        </span>
        <LanguagePicker
          value={allowedLanguages}
          onChange={setAllowedLanguages}
          inputName="allowed_languages"
          disabled={busy}
        />
      </div>
      <label className="!flex cursor-pointer items-center gap-2 text-ink">
        <input
          type="checkbox"
          name="is_public"
          defaultChecked
          className="accent-ink"
        />
        <span>Widoczna publicznie</span>
      </label>

      {error && <p role="alert">{error}</p>}

      <div>
        <button className="btn-primary" disabled={busy}>
          {busy ? "Zapisywanie…" : "Utwórz grupę"}
        </button>
      </div>
    </form>
  );
}

function AddProblemPanel({
  groupId,
  categories,
  groupAllowedLanguages,
  existingProblemIds = [],
  initialCategoryId,
  onCategoryCreated,
  onCreated,
  onClose,
}: Extract<Props, { kind: "problem" }>) {
  const [mode, setMode] = useState<"zip" | "pool">("zip");
  /** Skąd testy nowego zadania: paczka .zip albo ręcznie w oknie „Testy i grupy” po utworzeniu. */
  const [testsSource, setTestsSource] = useState<"zip" | "manual">("zip");
  const [evalMode, setEvalMode] = useState<EvalMode>("cpp_io");
  const [customLanguages, setCustomLanguages] = useState<LanguageId[] | null>(
    null
  );
  const [categoryId, setCategoryId] = useState<number>(
    initialCategoryId ?? categories[0]?.id ?? 0
  );
  const [dueDate, setDueDate] = useState("");
  const [creatingCat, setCreatingCat] = useState(false);
  const [newCatName, setNewCatName] = useState("");
  const [catBusy, setCatBusy] = useState(false);

  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [statementMd, setStatementMd] = useState("");
  const [previewStatement, setPreviewStatement] = useState(false);
  const [zipName, setZipName] = useState<string | null>(null);

  // Pula istniejących zadań
  const [pool, setPool] = useState<BankProblem[]>([]);
  const [loadingPool, setLoadingPool] = useState(false);
  const [poolSearch, setPoolSearch] = useState("");
  const [poolFilter, setPoolFilter] = useState<"all" | "private" | "public">("all");
  const [attachingId, setAttachingId] = useState<number | null>(null);

  useEffect(() => {
    if (
      initialCategoryId &&
      categories.some((c) => c.id === initialCategoryId)
    ) {
      setCategoryId(initialCategoryId);
    } else if (!categories.some((c) => c.id === categoryId) && categories[0]) {
      setCategoryId(categories[0].id);
    }
  }, [initialCategoryId, categories, categoryId]);

  useEffect(() => {
    if (mode !== "pool") return;
    const ctrl = new AbortController();
    setLoadingPool(true);
    fetchBankProblems(ctrl.signal)
      .then((items) => {
        if (!ctrl.signal.aborted) setPool(items);
      })
      .catch((err) => {
        if (!ctrl.signal.aborted && err instanceof Error) {
          setError(err.message);
        }
      })
      .finally(() => {
        if (!ctrl.signal.aborted) setLoadingPool(false);
      });
    return () => ctrl.abort();
  }, [mode]);

  async function handleCreateInlineCategory() {
    const trimmed = newCatName.trim();
    if (!trimmed) return;
    setCatBusy(true);
    setError("");
    try {
      const created = await createGroupTaskCategory(groupId, trimmed);
      onCategoryCreated?.(created);
      setCategoryId(created.id);
      setNewCatName("");
      setCreatingCat(false);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się utworzyć kategorii."
      );
    } finally {
      setCatBusy(false);
    }
  }

  async function submitZip(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    data.set("category_id", String(categoryId));
    data.set("statement_md", statementMd);
    if (testsSource === "manual") data.delete("tests_zip");
    if (evalMode !== "c_unit" && customLanguages && customLanguages.length > 0) {
      data.set("allowed_languages", JSON.stringify(customLanguages));
    } else {
      data.delete("allowed_languages");
    }
    if (dueDate) {
      data.set("due_date", dueDate);
    } else {
      data.delete("due_date");
    }

    setBusy(true);
    setError("");
    try {
      onCreated(await uploadProblem(groupId, data));
    } catch (err) {
      setError(err instanceof Error ? err.message : "Błąd zapisu.");
    } finally {
      setBusy(false);
    }
  }

  async function handleAttachExisting(problem: BankProblem) {
    setAttachingId(problem.id);
    setError("");
    try {
      const attached = await attachProblemToGroup(groupId, {
        problem_id: problem.id,
        category_id: categoryId || undefined,
        due_date: dueDate || null,
      });
      onCreated(attached);
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Nie udało się podpiąć zadania."
      );
    } finally {
      setAttachingId(null);
    }
  }

  const existingSet = new Set(existingProblemIds);
  const q = poolSearch.trim().toLocaleLowerCase("pl");
  const availableProblems = pool.filter(
    (p) =>
      !existingSet.has(p.id) &&
      (poolFilter === "all" ||
        (poolFilter === "public" ? p.is_shared : !p.is_shared)) &&
      (p.title.toLocaleLowerCase("pl").includes(q) ||
        p.slug.includes(q) ||
        `#${p.id}`.includes(q) ||
        (p.owner_username?.toLocaleLowerCase("pl").includes(q) ?? false))
  );

  const sourceTabs = [
    { value: "zip", label: "Nowe zadanie", icon: Upload },
    { value: "pool", label: "Z bazy zadań", icon: Plus },
  ] as const;

  return (
    <div className="sheet overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-line bg-code-bg px-5 py-4 sm:px-6">
        <div className="flex flex-wrap items-center gap-4">
                    <div role="group" aria-label="Źródło zadania" className="segmented">
            {sourceTabs.map(({ value, label, icon: Icon }) => (
              <button
                key={value}
                type="button"
                aria-pressed={mode === value}
                onClick={() => {
                  setMode(value);
                  setError("");
                }}
                className="segmented-btn"
              >
                <Icon className="size-3.5" />
                <span>{label}</span>
              </button>
            ))}
          </div>
        </div>

      </div>

      <div className="admin-form !gap-0 px-5 py-6 sm:px-6">
        {/* Wspólny wybór kategorii (z opcją utworzenia w locie) i terminu */}
        <section className="form-section form-section-first">
          <div className="form-section-head">
            <h3 className="form-section-title">Miejsce w grupie</h3>
            <p className="form-section-hint">W której kategorii pojawi się zadanie i do kiedy trzeba je oddać.</p>
          </div>
          <div className="grid gap-5 sm:grid-cols-2">
            <div className="grid content-start gap-2">
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium text-ink-soft">Kategoria</span>
                <button
                  type="button"
                  onClick={() => setCreatingCat((prev) => !prev)}
                  className="inline-flex cursor-pointer items-center gap-1 text-xs font-medium text-accent hover:underline"
                >
                  <FolderPlus className="size-3.5" />
                  <span>{creatingCat ? "Wybierz istniejącą" : "Nowa kategoria"}</span>
                </button>
              </div>

              {creatingCat ? (
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    value={newCatName}
                    onChange={(e) => setNewCatName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        void handleCreateInlineCategory();
                      } else if (e.key === "Escape") {
                        setCreatingCat(false);
                      }
                    }}
                    placeholder="Nazwa kategorii…"
                    maxLength={100}
                    autoFocus
                    className="flex-1"
                  />
                  <button
                    type="button"
                    disabled={catBusy || !newCatName.trim()}
                    onClick={() => void handleCreateInlineCategory()}
                    aria-label="Utwórz kategorię"
                    className="btn-primary !h-[2.25rem] !px-3"
                  >
                    <Check className="size-3.5" />
                  </button>
                </div>
              ) : (
                <select value={categoryId} onChange={(e) => setCategoryId(Number(e.target.value))}>
                  {categories.map((cat) => (
                    <option key={cat.id} value={cat.id}>
                      {cat.name}
                    </option>
                  ))}
                </select>
              )}
            </div>

            <div className="grid content-start gap-2">
              <div className="flex items-center justify-between gap-2">
                <span className="font-medium text-ink-soft">
                  Termin oddania <span className="font-normal text-ink-muted">(opcjonalnie)</span>
                </span>
                <div className="flex items-center gap-2 text-xs text-ink-muted">
                  <button
                    type="button"
                    onClick={() => setDueDate(addDaysIso(7))}
                    className="cursor-pointer hover:text-ink hover:underline"
                  >
                    +7 dni
                  </button>
                  <button
                    type="button"
                    onClick={() => setDueDate(addDaysIso(14))}
                    className="cursor-pointer hover:text-ink hover:underline"
                  >
                    +14 dni
                  </button>
                  {dueDate && (
                    <button
                      type="button"
                      onClick={() => setDueDate("")}
                      className="cursor-pointer text-red-700 hover:underline dark:text-red-300"
                    >
                      Wyczyść
                    </button>
                  )}
                </div>
              </div>
              <input
                type="date"
                max="9999-12-31"
                value={dueDate}
                onChange={(e) => setDueDate(e.target.value)}
              />
            </div>
          </div>
        </section>

        {mode === "zip" ? (
          <form onSubmit={submitZip} className="contents">
            <section className="form-section">
              <div className="form-section-head">
                <h3 className="form-section-title">Podstawowe informacje</h3>
              </div>
              <div className="grid gap-5 sm:grid-cols-[1fr_18rem]">
                <label>
                  Tytuł zadania
                  <input name="title" required placeholder="np. Najkrótsze ścieżki" />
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
                groupLanguages={groupAllowedLanguages}
                value={customLanguages}
                onChange={setCustomLanguages}
                disabled={busy}
              />
              <label className="!flex cursor-pointer items-center gap-2 !font-normal text-ink">
                <input
                  type="checkbox"
                  name="is_shared"
                  value="true"
                  className="accent-ink"
                />
                <span>Udostępnij również w publicznej bazie zadań prowadzących</span>
              </label>
            </section>

            <section className="form-section">
              <div className="flex flex-wrap items-end justify-between gap-3">
                <div className="form-section-head">
                  <h3 className="form-section-title">Treść zadania</h3>
                  <p className="form-section-hint">
                    Markdown (nagłówki, listy, tabele, kod) oraz LaTeX: <code>$x^2$</code>, <code>$$…$$</code>.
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
                  rows={10}
                  value={statementMd}
                  onChange={(e) => setStatementMd(e.target.value)}
                  placeholder={"## Opis\n\nDla danego $n$ wypisz…\n\n## Wejście\n\n…"}
                  aria-label="Treść zadania"
                  className="font-mono text-xs leading-relaxed"
                />
              )}
            </section>

            <section className="form-section">
              <div className="form-section-head">
                <h3 className="form-section-title">Limity i punktacja</h3>
              </div>
              <div className="grid gap-5 sm:grid-cols-3">
                <label>
                  Limit czasu (ms)
                  <input name="time_limit_ms" type="number" required min={100} max={30000} defaultValue={1000} />
                </label>
                <label>
                  Limit pamięci (MiB)
                  <input name="memory_limit_mb" type="number" required min={4} max={2048} defaultValue={256} />
                </label>
                <label>
                  Maks. punktów
                  <input name="max_score" type="number" required min={1} max={100000} defaultValue={100} />
                </label>
              </div>
            </section>

            <section className="form-section">
              <div className="flex flex-wrap items-end justify-between gap-3">
                <div className="form-section-head">
                  <h3 className="form-section-title">Testy</h3>
                  <p className="form-section-hint">Wgraj gotową paczkę albo dodaj testy ręcznie po utworzeniu zadania.</p>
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
                      {zipName ? "Kliknij, aby zmienić plik" : "maks. 64 MiB · do 1000 testów"}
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
                      Pary <code>.in</code> / <code>.out</code>, opcjonalnie <code>checker.cpp</code> lub{" "}
                      <code>harness.c</code>.
                    </li>
                    <li>
                      Grupy z nazw jak na OI: <code>abc1a</code>, <code>abc1b</code> → grupa 1;{" "}
                      <code>abc2a</code> → grupa 2; <code>abc0</code> lub <code>abc1ocen</code> → przykłady (0 pkt).
                    </li>
                    <li>
                      Paczka <code>1.in</code>, <code>2.in</code>… daje jedną grupę na test. Punkty dzielą się
                      równo — zmienisz je później w edycji zadania.
                    </li>
                  </ul>
                </>
              ) : (
                <p className="rounded-md bg-code-bg px-4 py-3.5 text-xs leading-relaxed text-ink-soft">
                  Zadanie powstanie bez testów, z jedną grupą na wszystkie punkty. Zaraz po utworzeniu
                  otworzy się okno „Testy i grupy”, w którym wpiszesz lub wczytasz testy i dodasz kolejne
                  grupy. Później znajdziesz je w menu ⋯ zadania.
                  {evalMode === "c_unit" &&
                    " Uwaga: zadania C z harness.c wymagają paczki .zip z plikiem harness.c."}
                </p>
              )}
            </section>

            {error && (
              <p role="alert" className="mb-5 rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs">
                {error}
              </p>
            )}

            <div className="form-footer">
              {onClose && (
                <button type="button" onClick={onClose} disabled={busy} className="btn-secondary">
                  Anuluj
                </button>
              )}
              <button className="btn-primary" disabled={busy}>
                {busy ? "Wgrywanie…" : "Dodaj zadanie"}
              </button>
            </div>
          </form>
        ) : (
          <section className="form-section">
            <div className="flex flex-wrap items-end justify-between gap-3">
              <div className="form-section-head">
                <h3 className="form-section-title">Wybierz zadanie z bazy</h3>
                <p className="form-section-hint">
                  Twoja baza prywatna oraz wspólna baza publiczna prowadzących.
                </p>
              </div>
              <div role="group" aria-label="Filtr bazy zadań" className="segmented">
                {(
                  [
                    ["all", "Wszystkie"],
                    ["private", "Prywatna"],
                    ["public", "Publiczna"],
                  ] as const
                ).map(([val, label]) => (
                  <button
                    key={val}
                    type="button"
                    aria-pressed={poolFilter === val}
                    onClick={() => setPoolFilter(val)}
                    className="segmented-btn"
                  >
                    {val === "private" && <Lock className="size-3" />}
                    {val === "public" && <Globe className="size-3" />}
                    <span>{label}</span>
                  </button>
                ))}
              </div>
            </div>

            {error && (
              <p role="alert" className="rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs">
                {error}
              </p>
            )}

            <div className="relative">
              <Search className="pointer-events-none absolute left-3 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted" />
              <input
                type="search"
                value={poolSearch}
                onChange={(e) => setPoolSearch(e.target.value)}
                placeholder="Szukaj po tytule, identyfikatorze lub #numerze…"
                className="!pl-9"
              />
            </div>

            {loadingPool ? (
              <p className="py-10 text-center text-xs text-ink-muted">Ładowanie bazy zadań…</p>
            ) : availableProblems.length === 0 ? (
              <p className="rounded-md border border-dashed border-line py-10 text-center text-xs text-ink-muted">
                {pool.length > 0 && pool.every((p) => existingSet.has(p.id))
                  ? "Wszystkie zadania z bazy są już przypisane do tej grupy."
                  : "Brak zadań pasujących do wybranych kryteriów."}
              </p>
            ) : (
              <ul className="max-h-[26rem] divide-y divide-line overflow-y-auto rounded-md border border-line bg-surface">
                {availableProblems.map((prob) => (
                  <li
                    key={prob.id}
                    className="flex flex-wrap items-center justify-between gap-4 px-4 py-3.5 hover:bg-subtle/40"
                  >
                    <div className="grid min-w-0 flex-1 gap-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-[13px] font-medium text-ink">{prob.title}</span>
                        <span className="rounded border border-line bg-subtle px-1.5 py-0.5 font-mono text-[10px] text-ink-soft">
                          {prob.eval_mode === "c_unit" ? "C17" : "I/O"}
                        </span>
                        <span className="inline-flex items-center gap-1 rounded border border-line bg-code-bg px-1.5 py-0.5 text-[10px] font-medium text-ink-muted">
                          {prob.is_shared ? (
                            <>
                              <Globe className="size-2.5" />
                              <span>
                                Publiczne
                                {prob.owner_username ? ` · ${prob.owner_username}` : ""}
                              </span>
                            </>
                          ) : (
                            <>
                              <Lock className="size-2.5" />
                              <span>Prywatne</span>
                            </>
                          )}
                        </span>
                      </div>
                      <div className="font-mono text-[11px] text-ink-muted tabular-nums">
                        #{prob.id} · {formatTimeLimit(prob.time_limit_ms)} ·{" "}
                        {Math.round(prob.memory_limit_kb / 1024)} MB · {prob.test_count} testów ·{" "}
                        {prob.max_points} pkt
                      </div>
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      <Link
                        to={`/bank/problems/${prob.id}${prob.is_shared ? "?from=public" : ""}`}
                        className="btn-ghost !h-8 !px-2.5 !text-xs"
                        title="Podgląd zadania w bazie"
                      >
                        <Eye className="size-3.5" />
                        <span>Podgląd</span>
                      </Link>
                      <button
                        type="button"
                        disabled={attachingId !== null}
                        onClick={() => void handleAttachExisting(prob)}
                        className="btn-secondary !h-8 !px-3 !text-xs shrink-0"
                      >
                        <Plus className="size-3.5" />
                        <span>{attachingId === prob.id ? "Dodawanie…" : "Podepnij"}</span>
                      </button>
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
      </div>
    </div>
  );
}
