import { Eye, ListChecks } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { fetchProblemDetail, updateProblem } from "../api";
import { BackLink } from "../components/BackLink";
import { ProblemLanguagePicker } from "../components/LanguagePicker";
import { MarkdownContent } from "../components/MarkdownContent";
import { groupLabel, rescale, splitEvenly } from "../testGroups";
import type { EvalMode, LanguageId, TestGroup } from "../types";

/** Strona „Edytuj treść i limity” (`/groups/:slug/problems/:id/edit` lub `/bank/problems/:id/edit`). */
export function EditProblemPage({
  problemId,
  groupAllowedLanguages,
  backPath,
  previewPath,
  testsPath,
  onSaved,
}: {
  problemId: number;
  groupAllowedLanguages?: LanguageId[];
  backPath: string;
  previewPath?: string;
  testsPath?: string;
  onSaved: () => void;
}) {
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const [title, setTitle] = useState("");
  const [evalMode, setEvalMode] = useState<EvalMode>("cpp_io");
  const [allowedLanguages, setAllowedLanguages] = useState<LanguageId[] | null>(
    null
  );
  const [statementMd, setStatementMd] = useState("");
  const [previewStatement, setPreviewStatement] = useState(false);
  const [starterCode, setStarterCode] = useState("");
  const [timeLimitMs, setTimeLimitMs] = useState(1000);
  const [memoryLimitMb, setMemoryLimitMb] = useState(256);
  const [maxSubmissions, setMaxSubmissions] = useState("");
  const [isShared, setIsShared] = useState(false);
  const [groups, setGroups] = useState<TestGroup[]>([]);
  const [maxScoreInput, setMaxScoreInput] = useState("");
  const groupNumbers = groups.map((g) => g.number);
  const groupSum = groups.reduce((sum, g) => sum + g.points, 0);

  function setGroupPoints(points: number[]) {
    setGroups((prev) => prev.map((g, i) => ({ ...g, points: points[i] })));
  }

  useEffect(() => {
    const ctrl = new AbortController();
    setLoading(true);
    fetchProblemDetail(problemId, ctrl.signal)
      .then((detail) => {
        if (ctrl.signal.aborted) return;
        setTitle(detail.title);
        setEvalMode(detail.eval_mode);
        setAllowedLanguages(detail.allowed_languages ?? null);
        setStatementMd(detail.statement_md || detail.statement);
        setStarterCode(detail.starter_code || "");
        setTimeLimitMs(detail.time_limit_ms);
        setMemoryLimitMb(Math.max(4, Math.round(detail.memory_limit_kb / 1024)));
        setMaxSubmissions(detail.max_submissions_per_user?.toString() ?? "");
        setIsShared(detail.is_shared);
        setGroups(detail.groups);
        setMaxScoreInput(String(detail.groups.reduce((sum, g) => sum + g.points, 0)));
        setLoading(false);
      })
      .catch((err) => {
        if (!ctrl.signal.aborted) {
          setError(err instanceof Error ? err.message : "Błąd wczytywania zadania.");
          setLoading(false);
        }
      });
    return () => ctrl.abort();
  }, [problemId]);

  async function handleSubmit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError("");
    try {
      const effectiveAllowed = evalMode === "c_unit" ? null : allowedLanguages;
      await updateProblem(problemId, {
        title,
        statement_md: statementMd,
        starter_code: starterCode,
        time_limit_ms: timeLimitMs,
        memory_limit_mb: memoryLimitMb,
        max_submissions_per_user: maxSubmissions.trim()
          ? Number(maxSubmissions)
          : null,
        groups: groups.map(({ id, name, points }) => ({ id, name, points })),
        allowed_languages: effectiveAllowed,
        is_shared: isShared,
      });
      onSaved();
      navigate(backPath);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Nie udało się zapisać zmian.");
    } finally {
      setBusy(false);
    }
  }

  const segmented = (active: boolean, label: string, onClick: () => void) => (
    <button type="button" aria-pressed={active} onClick={onClick} className="segmented-btn">
      {label}
    </button>
  );

  return (
    <section className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <BackLink to={backPath} />
          <h1 className="min-w-0 truncate text-[15px] font-semibold tracking-tight text-ink">
            Edytuj treść i limity
            {title && <span className="font-normal text-ink-muted"> · {title}</span>}
          </h1>
        </div>

        {(previewPath || testsPath) && (
          <div className="flex items-center gap-2">
            {previewPath && (
              <Link to={previewPath} className="btn-secondary !h-8 !text-xs">
                <Eye className="size-3.5 text-ink-muted" />
                <span>Podgląd</span>
              </Link>
            )}
            {testsPath && (
              <Link to={testsPath} className="btn-secondary !h-8 !text-xs">
                <ListChecks className="size-3.5 text-ink-muted" />
                <span>Testy i grupy</span>
              </Link>
            )}
          </div>
        )}
      </header>

      {loading ? (
        <p className="py-12 text-center text-xs text-ink-muted">Wczytywanie danych zadania…</p>
      ) : (
        <form onSubmit={handleSubmit} className="sheet admin-form !gap-0 px-5 py-6 sm:px-6">
          <section className="form-section form-section-first">
            <div className="form-section-head">
              <h2 className="form-section-title">Podstawowe informacje</h2>
            </div>
            <label>
              Tytuł zadania
              <input value={title} onChange={(e) => setTitle(e.target.value)} maxLength={255} required />
            </label>
            <ProblemLanguagePicker
              evalMode={evalMode}
              groupLanguages={groupAllowedLanguages}
              value={allowedLanguages}
              onChange={setAllowedLanguages}
              disabled={busy}
            />
            <label className="!flex cursor-pointer items-center gap-2 !font-normal text-ink">
              <input
                type="checkbox"
                checked={isShared}
                onChange={(e) => setIsShared(e.target.checked)}
                className="accent-ink"
              />
              <span>Udostępnij w publicznej bazie zadań ćwiczeniowców</span>
            </label>
          </section>

          <section className="form-section">
            <div className="flex flex-wrap items-end justify-between gap-3">
              <div className="form-section-head">
                <h2 className="form-section-title">Treść zadania</h2>
                <p className="form-section-hint">
                  Markdown (nagłówki, listy, tabele, kod) oraz LaTeX: <code>$x^2$</code>, <code>$$…$$</code>.
                </p>
              </div>
              <div role="group" aria-label="Tryb treści" className="segmented">
                {segmented(!previewStatement, "Edycja", () => setPreviewStatement(false))}
                {segmented(previewStatement, "Podgląd", () => setPreviewStatement(true))}
              </div>
            </div>
            {previewStatement ? (
              <div className="min-h-48 max-h-[32rem] overflow-y-auto rounded-md border border-line bg-surface px-5 py-4 text-[14px]">
                {statementMd.trim() ? (
                  <MarkdownContent source={statementMd} />
                ) : (
                  <span className="text-xs text-ink-muted">Brak treści.</span>
                )}
              </div>
            ) : (
              <textarea
                rows={14}
                value={statementMd}
                onChange={(e) => setStatementMd(e.target.value)}
                aria-label="Treść zadania"
                className="font-mono text-xs leading-relaxed"
                required
              />
            )}
            <label>
              Kod startowy (szablon)
              <textarea
                rows={6}
                value={starterCode}
                onChange={(e) => setStarterCode(e.target.value)}
                className="font-mono text-xs leading-relaxed"
              />
            </label>
          </section>

          <section className="form-section">
            <div className="form-section-head">
              <h2 className="form-section-title">Limity</h2>
              <p className="form-section-hint">
                Zmiana limitów nie ocenia zgłoszeń ponownie — po zwiększeniu limitu czasu użyj „Oceń
                ponownie zgłoszenia”, by wcześniejsze TLE mogły przejść.
              </p>
            </div>
            <div className="grid gap-5 sm:grid-cols-3">
              <label>
                Limit czasu (ms)
                <input
                  type="number"
                  min={100}
                  max={30000}
                  value={timeLimitMs}
                  onChange={(e) => setTimeLimitMs(Number(e.target.value))}
                  required
                />
              </label>
              <label>
                Limit pamięci (MiB)
                <input
                  type="number"
                  min={4}
                  max={2048}
                  value={memoryLimitMb}
                  onChange={(e) => setMemoryLimitMb(Number(e.target.value))}
                  required
                />
              </label>
              <label>
                Limit zgłoszeń na osobę
                <input
                  type="number"
                  min={1}
                  max={1000}
                  placeholder="bez limitu"
                  value={maxSubmissions}
                  onChange={(e) => setMaxSubmissions(e.target.value)}
                />
              </label>
            </div>
          </section>

          <section className="form-section">
            <div className="form-section-head">
              <h2 className="form-section-title">Punktacja</h2>
              <p className="form-section-hint">
                Zero-jedynkowa: grupa daje pełne punkty tylko, gdy wszystkie jej testy są zaliczone. Po
                zmianie punktów wyniki wcześniejszych zgłoszeń zostaną przeliczone (bez ponownego
                uruchamiania).
              </p>
            </div>
            <div className="flex flex-wrap items-end gap-4">
              <label className="w-40">
                Maks. punktów
                <input
                  type="number"
                  min={0}
                  max={100000}
                  value={maxScoreInput}
                  onChange={(e) => {
                    setMaxScoreInput(e.target.value);
                    const total = Number(e.target.value);
                    if (e.target.value.trim() && Number.isInteger(total) && total >= 0) {
                      setGroupPoints(rescale(groups.map((g) => g.points), groupNumbers, total));
                    }
                  }}
                />
              </label>
              <button
                type="button"
                className="btn-secondary !h-[2.25rem]"
                disabled={groups.length === 0}
                onClick={() => setGroupPoints(splitEvenly(groupSum, groupNumbers))}
              >
                Rozdziel równo
              </button>
              <span className="pb-2.5 text-xs text-ink-muted">
                {groups.length} {groups.length === 1 ? "grupa" : "grup"} ·{" "}
                {groups.reduce((n, g) => n + g.test_count, 0)} testów
              </span>
            </div>

            <div className="overflow-x-auto rounded-md border border-line">
              <table className="w-full text-left text-xs tabular-nums">
                <thead className="bg-code-bg text-ink-muted">
                  <tr>
                    <th className="px-4 py-2.5 font-medium">Nr</th>
                    <th className="px-4 py-2.5 font-medium">Nazwa</th>
                    <th className="px-4 py-2.5 text-right font-medium">Testy</th>
                    <th className="w-32 px-4 py-2.5 text-right font-medium">Punkty</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {groups.map((g) => (
                    <tr key={g.id}>
                      <td className="px-4 py-2 font-mono text-ink-muted">{g.number}</td>
                      <td className="px-4 py-2">
                        <input
                          aria-label={`Nazwa grupy ${g.number}`}
                          value={g.name}
                          maxLength={100}
                          placeholder={groupLabel(g.number)}
                          onChange={(e) =>
                            setGroups((prev) =>
                              prev.map((x) => (x.id === g.id ? { ...x, name: e.target.value } : x))
                            )
                          }
                          className="!h-8 w-full !text-xs"
                        />
                      </td>
                      <td className="px-4 py-2 text-right text-ink-muted">{g.test_count}</td>
                      <td className="px-4 py-2">
                        <input
                          aria-label={`Punkty grupy ${g.number}`}
                          type="number"
                          min={0}
                          max={100000}
                          value={g.points}
                          onChange={(e) => {
                            const points = Math.max(0, Math.floor(Number(e.target.value) || 0));
                            const next = groups.map((x) => (x.id === g.id ? { ...x, points } : x));
                            setGroups(next);
                            setMaxScoreInput(String(next.reduce((sum, x) => sum + x.points, 0)));
                          }}
                          className="!h-8 w-full text-right !text-xs"
                        />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </section>

          {error && (
            <p role="alert" className="mb-5 rounded-md border border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs">
              {error}
            </p>
          )}

          <div className="form-footer">
            <button type="button" onClick={() => navigate(backPath)} disabled={busy} className="btn-secondary">
              Anuluj
            </button>
            <button type="submit" disabled={busy} className="btn-primary">
              {busy ? "Zapisywanie…" : "Zapisz zmiany"}
            </button>
          </div>
        </form>
      )}
    </section>
  );
}
