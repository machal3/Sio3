import {
  ArrowLeft,
  BookOpen,
  Check,
  ChevronDown,
  ChevronRight,
  Code2,
  Copy,
  FileEdit,
  Terminal,
} from "lucide-react";
import { useEffect, useState } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { fetchProblemDetail, fetchSubmissionDetail } from "../api";
import {
  VerdictBadge,
  formatHeadlineVerdict,
} from "../components/VerdictBadge";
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
import type { SubmissionDetail, TestResult, VerdictStatus } from "../types";
import { groupLabel, groupTestResults } from "../testGroups";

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
  const [codeExpanded, setCodeExpanded] = useState(true);
  /** Grupy, których stan rozwinięcia użytkownik zmienił (domyślnie rozwinięte są tylko grupy z błędem). */
  const [toggledGroups, setToggledGroups] = useState<Set<number>>(new Set());
  const [groupMeta, setGroupMeta] = useState<Map<number, string>>(new Map());
  const problemIdForGroups = submission?.problem_id;
  useEffect(() => {
    if (!problemIdForGroups) return;
    const ctrl = new AbortController();
    fetchProblemDetail(problemIdForGroups, ctrl.signal)
      .then((p) =>
        setGroupMeta(new Map(p.groups.filter((g) => g.name).map((g) => [g.number, g.name])))
      )
      .catch(() => {}); // Bez nazw grup pokazujemy „Grupa N”.
    return () => ctrl.abort();
  }, [problemIdForGroups]);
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
      <div className="mx-auto w-full max-w-6xl px-4 py-12 text-sm text-ink-muted sm:px-6">
        Ładowanie raportu…
      </div>
    );
  }

  if (!submission) {
    return (
      <div className="mx-auto w-full max-w-6xl space-y-4 px-4 py-10 sm:px-6">
        <div
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 p-4 text-sm text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error ?? "Nie znaleziono zgłoszenia."}
        </div>
        <Link
          to="/submissions"
          className="inline-flex items-center gap-1.5 text-sm font-medium text-accent hover:underline"
        >
          <ArrowLeft className="size-4" />
          <span>Zgłoszenia</span>
        </Link>
      </div>
    );
  }

  const tests =
    submission.submission_results ?? submission.test_results ?? [];
  const maxTimeMs = submission.time_ms ?? submission.execution_time_ms;
  const timeLimitMs = Math.max(1, submission.problem_time_limit_ms || 1000);
  const isInProgress =
    submission.status === "PENDING" ||
    submission.status === "QUEUED" ||
    submission.status === "RUNNING";
  const codeLines = submission.source_code.replace(/\n$/, "").split("\n");
  const groups = groupTestResults(tests);
  const grouped = groups.some((g) => g.tests.length > 1);
  const renderTestRow = (tr: TestResult, nested: boolean) => {
                    const tMs = tr.time_ms ?? tr.execution_time_ms;
                    const ratio =
                      tMs !== null && tMs !== undefined
                        ? Math.min(1, Math.max(0.02, tMs / timeLimitMs))
                        : 0;

                    return (
                      <tr
                        key={tr.test_case_id}
                        className="transition-colors hover:bg-subtle/35"
                      >
                        <td className={`py-2.5 align-top ${nested ? "pl-9 pr-4" : "px-4"}`}>
                          <div className="flex flex-wrap items-baseline gap-2">
                            <span className="font-mono text-xs font-semibold text-ink">
                              #{tr.ordinal}
                            </span>
                            <span className="text-xs text-ink-muted">
                              {tr.test_name.replace(/^\d+\s*/, "")}
                            </span>
                          </div>
                          {tr.diagnostic && (
                            <div className="mt-1 inline-block rounded border border-orange-700/25 bg-orange-600/8 px-2 py-0.5 font-mono text-[11px] text-orange-900 dark:border-orange-400/25 dark:bg-orange-400/10 dark:text-orange-300">
                              {tr.diagnostic}
                            </div>
                          )}
                        </td>

                        <td className="px-4 py-2.5 align-top">
                          <VerdictBadge status={tr.status} />
                        </td>

                        <td className="px-4 py-2.5 align-middle">
                          <div className="flex max-w-xs items-center gap-3">
                            <span className="w-14 shrink-0 font-mono text-xs text-ink-soft">
                              {tMs !== null && tMs !== undefined
                                ? `${tMs} ms`
                                : "—"}
                            </span>
                            <div
                              className="relative h-1.5 flex-1 overflow-hidden rounded-full bg-subtle"
                              title="Czas względem limitu"
                            >
                              <div
                                className={`h-full rounded-full transition-all ${barColor(
                                  tr.status
                                )}`}
                                style={{ width: `${Math.round(ratio * 100)}%` }}
                              />
                            </div>
                          </div>
                        </td>

                        <td className="px-4 py-2.5 text-right align-top font-mono text-xs text-ink-soft">
                          {formatMemoryDetailed(tr.memory_kb)}
                        </td>

                        <td className="px-4 py-2.5 text-right align-top font-mono text-xs text-ink">
                          {tr.points} / {tr.max_points}
                        </td>
                      </tr>
                    );
  };

  return (
    <div className="mx-auto w-full max-w-6xl space-y-5 px-4 py-6 sm:px-6">
      <nav
        aria-label="Nawigacja zgłoszenia"
        className="flex flex-wrap items-center justify-between gap-3"
      >
        <Link
          to={
            submission.group_slug
              ? `/groups/${encodeURIComponent(submission.group_slug)}/submissions`
              : "/submissions"
          }
          className="inline-flex items-center gap-1.5 text-[13px] font-medium text-ink-soft transition-colors hover:text-ink"
        >
          <ArrowLeft className="size-4" />
          <span>Zgłoszenia</span>
        </Link>

        <div className="flex flex-wrap items-center gap-2">
          <Link
            to={submissionProblemPath(submission)}
            className="btn-secondary !h-8 !px-2.5 !text-xs"
          >
            <BookOpen className="size-3.5 text-ink-muted" />
            <span>Treść zadania</span>
          </Link>

          <button
            type="button"
            onClick={handleCopyToEditor}
            className="btn-primary !h-8 !px-3 !text-xs"
          >
            <FileEdit className="size-3.5" />
            <span>Otwórz w edytorze</span>
          </button>
        </div>
      </nav>

      <section className="sheet overflow-hidden">
        <div className="p-5 space-y-2">
          <div className="flex flex-wrap items-center gap-3">
            <VerdictBadge status={submission.status} size="lg" />
            <h1 className="text-lg font-semibold tracking-tight text-ink">
              {formatHeadlineVerdict(submission.status, tests)}
            </h1>
          </div>

          <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 text-xs text-ink-muted tabular-nums">
            <span className="font-mono font-medium text-ink-soft">
              #{submission.id}
            </span>
            <span aria-hidden="true">·</span>
            <Link
              to={submissionProblemPath(submission)}
              className="font-medium text-ink hover:text-accent"
            >
              {submission.problem_title}
            </Link>
            {submission.group_name && (
              <>
                <span aria-hidden="true">·</span>
                <span>{submission.group_name}</span>
              </>
            )}
            <span aria-hidden="true">·</span>
            <span className="font-mono font-medium text-ink-soft">
              {getLanguageMeta(submission.language).label}
            </span>
            <span aria-hidden="true">·</span>
            <time
              dateTime={submission.created_at}
              title={new Date(submission.created_at).toLocaleString("pl-PL")}
              className="font-mono"
            >
              {formatCompactTimestamp(submission.created_at)}
            </time>
          </div>
        </div>

        <dl className="grid grid-cols-2 divide-y divide-line border-t border-line bg-code-bg sm:grid-cols-4 sm:divide-x sm:divide-y-0 tabular-nums">
          <div className="px-5 py-3">
            <dt className="text-[11px] font-medium text-ink-muted">Punkty</dt>
            <dd className="mt-1">
              {(() => {
                const scoreMeta = scoreBadgeMeta(
                  submission.score,
                  submission.max_score,
                  { showMax: true }
                );
                return (
                  <span
                    title={scoreMeta.title}
                    className={`inline-flex h-7 min-w-14 items-center justify-center rounded-md border px-2 font-mono text-xs font-semibold tabular-nums leading-none ${scoreMeta.classes}`}
                  >
                    {scoreMeta.label}
                  </span>
                );
              })()}
            </dd>
          </div>

          <div className="border-l border-line px-5 py-3 sm:border-l-0">
            <dt className="text-[11px] font-medium text-ink-muted">
              Zaliczone testy
            </dt>
            <dd className="mt-0.5 font-mono text-sm font-semibold text-ink">
              {tests.length > 0
                ? `${tests.filter((t) => t.status === "OK").length} / ${
                    tests.length
                  }`
                : "—"}
            </dd>
          </div>

          <div className="px-5 py-3">
            <dt className="text-[11px] font-medium text-ink-muted">
              Czas maks.
            </dt>
            <dd className="mt-0.5 font-mono text-sm font-semibold text-ink">
              {maxTimeMs !== null && maxTimeMs !== undefined ? (
                <>
                  {maxTimeMs} ms{" "}
                  <span className="text-xs font-normal text-ink-muted">
                    / {timeLimitMs} ms
                  </span>
                </>
              ) : (
                "—"
              )}
            </dd>
          </div>

          <div className="border-l border-line px-5 py-3 sm:border-l-0">
            <dt className="text-[11px] font-medium text-ink-muted">
              Pamięć maks.
            </dt>
            <dd className="mt-0.5 font-mono text-sm font-semibold text-ink">
              {formatMemoryDetailed(submission.memory_kb)}
            </dd>
          </div>
        </dl>
      </section>

      {submission.status === "CE" && (
        <section className="sheet overflow-hidden">
          <div className="flex items-center gap-2 border-b border-line bg-code-bg px-4 py-2.5 text-xs font-semibold text-ink">
            <Terminal className="size-3.5 text-ink-muted" />
            <span>Komunikat kompilatora</span>
          </div>
          <pre className="overflow-x-auto whitespace-pre-wrap bg-surface p-4 text-xs leading-relaxed text-ink">
            {submission.compiler_output || "Brak szczegółowego komunikatu."}
          </pre>
        </section>
      )}

      {submission.status !== "CE" && (
        <section className="sheet overflow-hidden">
          <div className="flex items-center justify-between border-b border-line bg-code-bg px-4 py-2.5">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-ink-muted">
              Testy
            </h2>
          </div>

          {tests.length === 0 ? (
            <div className="px-4 py-8 text-center text-sm text-ink-muted">
              {isInProgress
                ? "Trwa wykonywanie testów…"
                : "Brak zapisanych wyników testów."}
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-sm tabular-nums">
                <thead className="border-b border-line bg-surface text-[11px] font-semibold uppercase tracking-wider text-ink-muted">
                  <tr>
                    <th className="w-56 px-4 py-2">Test</th>
                    <th className="w-32 px-4 py-2">Status</th>
                    <th className="px-4 py-2">Czas</th>
                    <th className="w-36 px-4 py-2 text-right">Pamięć</th>
                    <th className="w-28 px-4 py-2 text-right">Punkty</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {grouped
                    ? groups.flatMap((g) => {
                        const expanded =
                          (g.status !== "OK") !== toggledGroups.has(g.number);
                        const meta = groupMeta.get(g.number);
                        return [
                          <tr
                            key={`g${g.number}`}
                            className="cursor-pointer bg-code-bg/60 hover:bg-subtle/50"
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
                                {groupLabel(g.number, meta)}
                                <span className="font-normal text-ink-muted">
                                  ({g.tests.length} {g.tests.length === 1 ? "test" : "testów"})
                                </span>
                              </button>
                            </td>
                            <td className="px-4 py-2 align-middle">
                              <VerdictBadge status={g.status} />
                            </td>
                            <td className="px-4 py-2 align-middle font-mono text-xs text-ink-soft">
                              {g.maxTimeMs !== null ? `maks. ${g.maxTimeMs} ms` : "—"}
                            </td>
                            <td />
                            <td className="px-4 py-2 text-right align-middle font-mono text-xs font-semibold text-ink">
                              {g.points} / {g.maxPoints}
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

      <section className="sheet overflow-hidden">
        <div className="flex items-center justify-between border-b border-line bg-code-bg px-4 py-2">
          <button
            type="button"
            onClick={() => setCodeExpanded((prev) => !prev)}
            className="inline-flex cursor-pointer items-center gap-2 text-xs font-semibold text-ink"
          >
            {codeExpanded ? (
              <ChevronDown className="size-3.5 text-ink-muted" />
            ) : (
              <ChevronRight className="size-3.5 text-ink-muted" />
            )}
            <Code2 className="size-3.5 text-ink-muted" />
            <span>Kod źródłowy</span>
            <span className="font-mono font-normal text-ink-muted tabular-nums">
              ({codeLines.length})
            </span>
          </button>

          <button
            type="button"
            onClick={() => void handleCopyRawCode()}
            className="btn-ghost !h-7 !px-2 !text-xs"
          >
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
        </div>

        {codeExpanded && (
          <div className="overflow-x-auto bg-surface">
            <pre className="py-3 text-xs leading-relaxed text-ink tabular-nums">
              {codeLines.map((line, i) => (
                <div
                  key={i}
                  className="table-row hover:bg-subtle/40"
                >
                  <span className="table-cell w-12 select-none border-r border-line bg-code-bg px-3 text-right text-ink-muted">
                    {i + 1}
                  </span>
                  <span className="table-cell whitespace-pre pl-4 pr-6">
                    {line}
                  </span>
                </div>
              ))}
            </pre>
          </div>
        )}
      </section>
    </div>
  );
}
