import {
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Copy,
  FileEdit,
  Terminal,
  X,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { fetchProblemDetail, fetchSubmissionDetail } from "../api";
import { BackLink } from "../components/BackLink";
import { VerdictBadge, getVerdictMeta } from "../components/VerdictBadge";
import { getLanguageMeta } from "../languages";
import { solutionPath, submissionProblemPath } from "../navigation";
import { scoreBadgeMeta } from "../scoreBadge";
import {
  formatCompactTimestamp,
  formatMemoryDetailed,
  recordSubmissionEvaluated,
  saveCodeDraft,
  setLastProblemId,
} from "../storage";
import type { ProblemDetail, SubmissionDetail, TestResult, VerdictStatus } from "../types";
import { groupLabel, groupTestResults } from "../testGroups";

/** Ten sam układ co strony zadań i wysyłania. */
const LAYOUT = "mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6";

function barColor(status: VerdictStatus): string {
  if (status === "TLE" || status === "MLE") return "bg-amber-500";
  if (status !== "OK") return "bg-red-500 dark:bg-red-400";
  return "bg-emerald-600 dark:bg-emerald-400";
}

export function SubmissionDetailPage() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const submissionId = Number(id);

  const [submission, setSubmission] = useState<SubmissionDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  /** `null` = domyślnie: kod rozwinięty tylko przy błędzie kompilacji. */
  const [codeExpanded, setCodeExpanded] = useState<boolean | null>(null);
  /** Grupy, których stan rozwinięcia użytkownik zmienił (domyślnie rozwinięte są tylko grupy z błędem). */
  const [toggledGroups, setToggledGroups] = useState<Set<number>>(new Set());
  /** Nazwy grup i lista wszystkich testów zadania (do pokazania testów jeszcze niewykonanych). */
  const [problemInfo, setProblemInfo] = useState<ProblemDetail | null>(null);
  const problemIdForGroups = submission?.problem_id;
  useEffect(() => {
    if (!problemIdForGroups) return;
    const ctrl = new AbortController();
    fetchProblemDetail(problemIdForGroups, ctrl.signal)
      .then(setProblemInfo)
      .catch(() => {}); // Bez tego pokazujemy „Grupa N” i tylko gotowe wyniki.
    return () => ctrl.abort();
  }, [problemIdForGroups]);
  const groupMeta = new Map(
    (problemInfo?.groups ?? []).filter((g) => g.name).map((g) => [g.number, g.name])
  );
  const [copiedCode, setCopiedCode] = useState(false);

  useEffect(() => {
    if (!Number.isInteger(submissionId) || submissionId <= 0) {
      setError("Niepoprawny identyfikator zgłoszenia.");
      setLoading(false);
      return;
    }

    let cancelled = false;
    let timerId: number | undefined;

    const loadOnce = async () => {
      try {
        const detail = await fetchSubmissionDetail(submissionId);
        if (cancelled) return;
        setSubmission(detail);
        setLoading(false);

        const inProgress =
          detail.status === "PENDING" ||
          detail.status === "QUEUED" ||
          detail.status === "RUNNING";

        if (inProgress) {
          timerId = window.setTimeout(loadOnce, 800);
        } else {
          recordSubmissionEvaluated(
            detail.problem_id,
            detail.id,
            detail.status
          );
        }
      } catch (err: unknown) {
        if (!cancelled) {
          setLoading(false);
          setError(
            err instanceof Error
              ? err.message
              : "Nie udało się pobrać raportu zgłoszenia."
          );
        }
      }
    };

    void loadOnce();

    return () => {
      cancelled = true;
      if (timerId !== undefined) window.clearTimeout(timerId);
    };
  }, [submissionId]);

  const handleCopyToEditor = () => {
    if (!submission) return;
    const lang =
      submission.language ??
      (submission.problem_eval_mode === "c_unit" ? "c17" : "cpp20");
    saveCodeDraft(submission.problem_id, submission.source_code, lang);
    setLastProblemId(submission.problem_id, submission.group_slug);
    navigate(solutionPath(submission.group_slug, submission.problem_id), {
      state: {
        restoredFromSubmissionId: submission.id,
        restoredLanguage: lang,
      },
    });
  };

  const handleCopyRawCode = async () => {
    if (!submission) return;
    try {
      await navigator.clipboard.writeText(submission.source_code);
      setCopiedCode(true);
      window.setTimeout(() => setCopiedCode(false), 1500);
    } catch {
      // Brak dostępu do schowka
    }
  };

  if (loading) {
    return (
      <section className={LAYOUT}>
        <p className="py-6 text-sm text-ink-muted">Ładowanie zgłoszenia…</p>
      </section>
    );
  }

  if (!submission) {
    return (
      <section className={LAYOUT}>
        <header className="flex items-center gap-3">
          <BackLink to="/submissions" />
        </header>
        <div
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 p-4 text-sm text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error ?? "Nie znaleziono zgłoszenia."}
        </div>
      </section>
    );
  }

  const results =
    submission.submission_results ?? submission.test_results ?? [];
  const maxTimeMs = submission.time_ms ?? submission.execution_time_ms;
  const timeLimitMs = Math.max(1, submission.problem_time_limit_ms || 1000);
  const isInProgress =
    submission.status === "PENDING" ||
    submission.status === "QUEUED" ||
    submission.status === "RUNNING";
  const tests = isInProgress ? withPendingTests(results, submission.status, problemInfo) : results;
  const doneCount = results.length;
  const totalCount = tests.length;
  const stageLabel =
    submission.status === "RUNNING"
      ? doneCount === 0
        ? "Kompilacja i uruchamianie…"
        : `Testowanie · ${doneCount} / ${totalCount}`
      : "Oczekuje w kolejce…";
  const codeLines = submission.source_code.replace(/\n$/, "").split("\n");
  const groups = groupTestResults(tests);
  const grouped = groups.some((g) => g.tests.length > 1);
  const passed = results.filter((t) => t.status === "OK").length;
  const firstFailed = isInProgress ? undefined : results.find((t) => t.status !== "OK");
  const verdict = getVerdictMeta(submission.status);
  const score = scoreBadgeMeta(submission.score, submission.max_score, { showMax: false });
  const memoryLimitKb = submission.problem_memory_limit_kb;
  const overTime = maxTimeMs !== null && maxTimeMs !== undefined && maxTimeMs > timeLimitMs;
  const showCode = codeExpanded ?? submission.status === "CE";
  const warnings =
    submission.status !== "CE" && submission.status !== "SE" && !isInProgress
      ? submission.compiler_output?.trim()
      : undefined;

  const scrollToTest = (ordinal: number) =>
    document
      .getElementById(`test-${ordinal}`)
      ?.scrollIntoView({ behavior: "smooth", block: "center" });

  const renderTestRow = (tr: TestResult, nested: boolean) => {
    const tMs = tr.time_ms ?? tr.execution_time_ms;
    const waiting = isWaiting(tr.status);
    const failed = !waiting && tr.status !== "OK";
    const ratio = tMs !== null && tMs !== undefined ? Math.min(1, Math.max(0.03, tMs / timeLimitMs)) : 0;
    const extraName = tr.test_name.replace(/^\d+\s*/, "");

    return (
      <tr
        key={tr.test_case_id}
        id={`test-${tr.ordinal}`}
        className={`${waiting ? "opacity-50" : "pw-row-in"} ${
          failed ? "bg-red-500/[0.04] dark:bg-red-400/[0.05]" : ""
        }`}
      >
        <td className={`py-2 align-top ${nested ? "pl-10 pr-3" : "px-4"}`}>
          <span className="font-mono text-xs font-medium text-ink">#{tr.ordinal}</span>
          {extraName && <span className="ml-2 text-xs text-ink-muted">{extraName}</span>}
          {tr.diagnostic && (
            <div className="mt-1 max-w-md break-words font-mono text-[11px] leading-snug text-orange-800 dark:text-orange-300">
              {tr.diagnostic}
            </div>
          )}
        </td>
        <td className="px-3 py-2 align-top">
          <VerdictBadge status={tr.status} size="sm" />
        </td>
        <td className="px-3 py-2 align-top">
          <div className="flex items-center gap-2.5">
            <span className="w-16 shrink-0 text-right font-mono text-xs text-ink-soft">
              {tMs !== null && tMs !== undefined ? `${tMs} ms` : "—"}
            </span>
            {!waiting && (
              <div
                className="hidden h-1 w-24 overflow-hidden rounded-full bg-subtle sm:block"
                title={`${Math.round((ratio || 0) * 100)}% limitu czasu`}
              >
                <div
                  className={`h-full rounded-full ${barColor(tr.status)}`}
                  style={{ width: `${Math.round(ratio * 100)}%` }}
                />
              </div>
            )}
          </div>
        </td>
        <td className="px-3 py-2 text-right align-top font-mono text-xs text-ink-soft">
          {formatMemoryDetailed(tr.memory_kb)}
        </td>
        <td className="px-4 py-2 text-right align-top font-mono text-xs text-ink">
          {nested || waiting ? "" : tr.max_points > 0 ? `${tr.points} / ${tr.max_points}` : "—"}
        </td>
      </tr>
    );
  };

  return (
    <section className={LAYOUT}>
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-3">
          <BackLink to={listPath(submission.group_slug)} />
          <h1 className="min-w-0 truncate text-[15px] font-semibold tracking-tight text-ink">
            Zgłoszenie #{submission.id}
            <span className="font-normal text-ink-muted"> · {submission.problem_title}</span>
          </h1>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <button
            type="button"
            onClick={() => setCodeExpanded(!showCode)}
            aria-pressed={showCode}
            className={`btn-secondary !h-9 !px-3 !text-[13px] ${showCode ? "!bg-subtle" : ""}`}
          >
            <Code2 className="size-4 text-ink-muted" />
            <span>Kod źródłowy</span>
          </button>
          <button type="button" onClick={handleCopyToEditor} className="btn-primary !h-9 !px-3 !text-[13px]">
            <FileEdit className="size-4" />
            <span>Popraw w edytorze</span>
          </button>
        </div>
      </header>

      {showCode && (
        <section className="sheet overflow-hidden">
          <div className="flex items-center justify-between gap-2 bg-code-bg px-4 py-2">
            <span className="inline-flex items-center gap-2 text-xs font-semibold text-ink">
              <Code2 className="size-3.5 text-ink-muted" />
              Kod źródłowy
              <span className="font-normal text-ink-muted tabular-nums">
                · {getLanguageMeta(submission.language).label} · {codeLines.length} linii
              </span>
            </span>
            <div className="flex items-center gap-1">
              <button type="button" onClick={() => void handleCopyRawCode()} className="btn-ghost !h-7 !px-2 !text-xs">
                {copiedCode ? (
                  <>
                    <Check className="size-3.5 text-emerald-600 dark:text-emerald-400" />
                    <span>Skopiowano</span>
                  </>
                ) : (
                  <>
                    <Copy className="size-3.5" />
                    <span>Kopiuj</span>
                  </>
                )}
              </button>
              <button
                type="button"
                onClick={() => setCodeExpanded(false)}
                aria-label="Ukryj kod źródłowy"
                title="Ukryj kod"
                className="btn-ghost !h-7 !px-1.5"
              >
                <X className="size-3.5" />
              </button>
            </div>
          </div>
          <div className="max-h-[36rem] overflow-auto border-t border-line bg-surface">
            <pre className="py-3 font-mono text-xs leading-relaxed text-ink tabular-nums">
              {codeLines.map((line, i) => (
                <div key={i} className="table-row hover:bg-subtle/40">
                  <span className="table-cell w-12 select-none pr-3 text-right text-ink-muted/70">{i + 1}</span>
                  <span className="table-cell whitespace-pre pl-3 pr-6">{line}</span>
                </div>
              ))}
            </pre>
          </div>
        </section>
      )}

      <section className="sheet overflow-hidden">
        <div className="flex flex-wrap items-start justify-between gap-4 p-5">
          <div className="min-w-0 space-y-2">
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <VerdictBadge status={submission.status} size="lg" />
              <h1 className="text-xl font-semibold tracking-tight text-ink">
                {isInProgress ? (submission.status === "RUNNING" ? "Sprawdzanie…" : "W kolejce…") : verdict.label}
              </h1>
              {firstFailed && submission.status !== "CE" && (
                <button
                  type="button"
                  onClick={() => scrollToTest(firstFailed.ordinal)}
                  className="cursor-pointer text-sm text-ink-muted underline decoration-dotted underline-offset-4 hover:text-ink"
                >
                  na teście #{firstFailed.ordinal}
                </button>
              )}
            </div>
            <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-ink-muted">
              <Link
                to={submissionProblemPath(submission)}
                title="Otwórz treść zadania"
                className="font-medium text-ink hover:text-accent hover:underline"
              >
                {submission.problem_title}
              </Link>
              <span aria-hidden="true">·</span>
              <span>{getLanguageMeta(submission.language).label}</span>
              <span aria-hidden="true">·</span>
              <time dateTime={submission.created_at} title={new Date(submission.created_at).toLocaleString("pl-PL")}>
                {formatCompactTimestamp(submission.created_at)}
              </time>
            </p>
          </div>

          <div
            title={score.title}
            className={`flex shrink-0 items-baseline gap-1 rounded-lg border px-4 py-2 font-mono tabular-nums ${score.classes}`}
          >
            <span className="text-2xl font-semibold leading-none">{isInProgress ? "…" : score.label}</span>
            {submission.max_score ? (
              <span className="text-xs opacity-75">/ {submission.max_score} pkt</span>
            ) : null}
          </div>
        </div>

        {submission.status !== "CE" && (
          <dl className="flex flex-wrap gap-x-8 gap-y-2 border-t border-line bg-code-bg px-5 py-3 text-xs tabular-nums">
            <Stat label="Testy">
              {totalCount > 0 ? `${passed} / ${totalCount} zaliczone` : "—"}
            </Stat>
            <Stat label="Czas maks.">
              <span className={overTime ? "text-amber-700 dark:text-amber-300" : ""}>
                {maxTimeMs !== null && maxTimeMs !== undefined ? `${maxTimeMs} ms` : "—"}
              </span>
              <span className="text-ink-muted"> / {timeLimitMs} ms</span>
            </Stat>
            <Stat label="Pamięć maks.">
              {formatMemoryDetailed(submission.memory_kb)}
              <span className="text-ink-muted"> / {Math.round(memoryLimitKb / 1024)} MB</span>
            </Stat>
          </dl>
        )}

        {isInProgress && (
          <div className="border-t border-line px-5 py-3" aria-live="polite">
            <div className="mb-1.5 flex items-center justify-between text-xs">
              <span className="font-medium text-ink-soft">{stageLabel}</span>
              {doneCount > 0 && totalCount > 0 && (
                <span className="font-mono text-ink-muted tabular-nums">
                  {Math.round((doneCount / totalCount) * 100)}%
                </span>
              )}
            </div>
            <div className="h-1.5 overflow-hidden rounded-full bg-subtle">
              {doneCount > 0 && totalCount > 0 ? (
                <div
                  className="h-full rounded-full bg-accent transition-[width] duration-500 ease-out"
                  style={{ width: `${(doneCount / totalCount) * 100}%` }}
                />
              ) : (
                <div className="h-full w-full animate-pulse rounded-full bg-accent/40" />
              )}
            </div>
          </div>
        )}
      </section>

      {submission.status === "CE" && (
        <section className="sheet overflow-hidden">
          <SectionHeader icon={<Terminal className="size-3.5 text-ink-muted" />} title="Komunikat kompilatora" />
          <pre className="max-h-[28rem] overflow-auto whitespace-pre-wrap bg-surface p-4 font-mono text-xs leading-relaxed text-ink">
            {submission.compiler_output || "Brak szczegółowego komunikatu."}
          </pre>
        </section>
      )}

      {submission.status !== "CE" && (
        <section className="sheet overflow-hidden">
          {tests.length === 0 ? (
            <div className="px-4 py-10 text-center text-sm text-ink-muted">
              {isInProgress ? "Za chwilę pojawią się wyniki testów…" : "Brak zapisanych wyników testów."}
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-sm tabular-nums">
                <thead className="border-b border-line bg-code-bg text-[11px] font-medium text-ink-muted">
                  <tr>
                    <th className="px-4 py-2 font-medium">Test</th>
                    <th className="w-24 px-3 py-2 font-medium">Wynik</th>
                    <th className="w-52 px-3 py-2 font-medium">Czas</th>
                    <th className="w-28 px-3 py-2 text-right font-medium">Pamięć</th>
                    <th className="w-24 px-4 py-2 text-right font-medium">Punkty</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {grouped
                    ? groups.flatMap((g) => {
                        // W trakcie sprawdzania wszystkie grupy są rozwinięte, żeby było widać kolejne testy.
                        const expanded =
                          (isInProgress || g.status !== "OK") !== toggledGroups.has(g.number);
                        const waiting = isWaiting(g.status);
                        const groupScore = scoreBadgeMeta(g.points, g.maxPoints, { showMax: true });
                        return [
                          <tr
                            key={`g${g.number}`}
                            className="cursor-pointer bg-subtle/30 hover:bg-subtle/60"
                            onClick={() =>
                              setToggledGroups((prev) => {
                                const next = new Set(prev);
                                if (next.has(g.number)) next.delete(g.number);
                                else next.add(g.number);
                                return next;
                              })
                            }
                          >
                            <td className="px-4 py-2 align-middle">
                              <button
                                type="button"
                                aria-expanded={expanded}
                                className="inline-flex cursor-pointer items-center gap-1.5 text-xs font-semibold text-ink"
                              >
                                {expanded ? (
                                  <ChevronDown className="size-3.5 text-ink-muted" />
                                ) : (
                                  <ChevronRight className="size-3.5 text-ink-muted" />
                                )}
                                {groupLabel(g.number, groupMeta.get(g.number))}
                                <span className="font-normal text-ink-muted">· {g.tests.length}</span>
                              </button>
                            </td>
                            <td className="px-3 py-2 align-middle">
                              <VerdictBadge status={g.status} size="sm" />
                            </td>
                            <td className="px-3 py-2 align-middle">
                              <span className="inline-block w-16 text-right font-mono text-xs text-ink-muted">
                                {g.maxTimeMs !== null ? `${g.maxTimeMs} ms` : "—"}
                              </span>
                            </td>
                            <td />
                            <td className="px-4 py-2 text-right align-middle">
                              {waiting ? (
                                <span className="font-mono text-xs text-ink-muted">—</span>
                              ) : g.maxPoints > 0 ? (
                                <span
                                  title={groupScore.title}
                                  className={`inline-flex rounded border px-1.5 py-0.5 font-mono text-[11px] font-semibold ${groupScore.classes}`}
                                >
                                  {groupScore.label}
                                </span>
                              ) : (
                                <span className="text-[11px] text-ink-muted">bez punktów</span>
                              )}
                            </td>
                          </tr>,
                          ...(expanded ? g.tests.map((tr) => renderTestRow(tr, true)) : []),
                        ];
                      })
                    : tests.map((tr) => renderTestRow(tr, false))}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}

      {warnings && (
        <details className="sheet group overflow-hidden">
          <summary className="flex cursor-pointer list-none items-center gap-2 bg-code-bg px-4 py-2.5 text-xs font-semibold text-ink">
            <ChevronRight className="size-3.5 text-ink-muted transition-transform group-open:rotate-90" />
            <Terminal className="size-3.5 text-ink-muted" />
            Ostrzeżenia kompilatora
          </summary>
          <pre className="max-h-80 overflow-auto whitespace-pre-wrap border-t border-line bg-surface p-4 font-mono text-xs leading-relaxed text-ink-soft">
            {warnings}
          </pre>
        </details>
      )}

    </section>
  );
}

function listPath(groupSlug?: string | null): string {
  return groupSlug ? `/groups/${encodeURIComponent(groupSlug)}/submissions` : "/submissions";
}

function Stat({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="flex items-baseline gap-2">
      <dt className="text-ink-muted">{label}</dt>
      <dd className="font-mono font-medium text-ink">{children}</dd>
    </div>
  );
}

function SectionHeader({ icon, title }: { icon: React.ReactNode; title: string }) {
  return (
    <div className="flex items-center gap-2 border-b border-line bg-code-bg px-4 py-2.5 text-xs font-semibold text-ink">
      {icon}
      <span>{title}</span>
    </div>
  );
}

function isWaiting(status: VerdictStatus): boolean {
  return status === "PENDING" || status === "QUEUED" || status === "RUNNING";
}

/**
 * Uzupełnia gotowe wyniki o testy jeszcze niewykonane (jako PENDING; bieżący jako RUNNING).
 * Pomija resztę grupy, w której test już nie przeszedł — sędzia jej nie uruchamia.
 */
function withPendingTests(
  results: TestResult[],
  status: VerdictStatus,
  problem: ProblemDetail | null
): TestResult[] {
  if (!problem) return results;
  const done = new Map(results.map((r) => [r.test_case_id, r]));
  const failedGroups = new Set(
    results.filter((r) => r.status !== "OK").map((r) => r.group_number)
  );
  const points = new Map(problem.groups.map((g) => [g.number, g.points]));
  let runningMarked = status !== "RUNNING" || results.length === 0;
  const merged: TestResult[] = [];
  for (const tc of [...problem.test_cases].sort((a, b) => a.ordinal - b.ordinal)) {
    const result = done.get(tc.id);
    if (result) {
      merged.push(result);
      continue;
    }
    if (failedGroups.has(tc.group_number)) continue;
    merged.push({
      test_case_id: tc.id,
      ordinal: tc.ordinal,
      test_order: tc.test_order,
      test_name: tc.name,
      status: runningMarked ? "PENDING" : "RUNNING",
      execution_time_ms: null,
      time_ms: null,
      memory_kb: null,
      points: 0,
      max_points: points.get(tc.group_number) ?? 0,
      group_number: tc.group_number,
    });
    runningMarked = true;
  }
  return merged;
}
