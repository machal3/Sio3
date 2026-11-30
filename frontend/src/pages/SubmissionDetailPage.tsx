import {
  ArrowLeft,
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
import { solutionPath, submissionProblemPath } from "../navigation";
import { fetchSubmissionDetail } from "../api";
import { VerdictBadge, formatHeadlineVerdict } from "../components/VerdictBadge";
import {
  formatMemoryDetailed,
  recordSubmissionEvaluated,
  saveCodeDraft,
} from "../storage";
import type { SubmissionDetail, VerdictStatus } from "../types";

function barColor(status: VerdictStatus, ratio: number): string {
  if (status === "TLE") return "bg-amber-500";
  if (status !== "OK") return "bg-red-500";
  if (ratio > 0.75) return "bg-amber-500";
  return "bg-emerald-500";
}

export function SubmissionDetailPage() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const submissionId = Number(id);

  const [submission, setSubmission] = useState<SubmissionDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [codeExpanded, setCodeExpanded] = useState(true);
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
          recordSubmissionEvaluated(detail.problem_id, detail.id, detail.status);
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
    saveCodeDraft(submission.problem_id, submission.source_code);
    navigate(solutionPath(submission.group_slug, submission.problem_id), {
      state: { restoredFromSubmissionId: submission.id },
    });
  };

  const handleCopyRawCode = async () => {
    if (!submission) return;
    try {
      await navigator.clipboard.writeText(submission.source_code);
      setCopiedCode(true);
      window.setTimeout(() => setCopiedCode(false), 1600);
    } catch {
      // Brak dostępu do schowka
    }
  };

  if (loading) {
    return (
      <div className="mx-auto max-w-7xl px-4 py-12 text-center text-sm text-zinc-500 dark:text-zinc-400">
        Ładowanie raportu zgłoszenia...
      </div>
    );
  }

  if (!submission) {
    return (
      <div className="mx-auto max-w-3xl px-4 py-10 space-y-4">
        <div className="rounded-lg border border-red-500/40 bg-red-500/10 p-4 text-sm text-red-700 dark:text-red-300">
          {error ?? "Nie znaleziono zgłoszenia."}
        </div>
        <Link
          to="/submissions"
          className="inline-flex items-center gap-1.5 text-sm font-medium text-sky-600 dark:text-sky-400 hover:underline"
        >
          <ArrowLeft className="h-4 w-4" />
          <span>Wróć do listy zgłoszeń</span>
        </Link>
      </div>
    );
  }

  const tests = submission.submission_results ?? submission.test_results ?? [];
  const maxTimeMs = submission.time_ms ?? submission.execution_time_ms;
  const timeLimitMs = Math.max(1, submission.problem_time_limit_ms || 1000);
  const isInProgress =
    submission.status === "PENDING" ||
    submission.status === "QUEUED" ||
    submission.status === "RUNNING";

  return (
    <div className="mx-auto w-full max-w-7xl px-4 py-6 sm:px-6 space-y-6">
      {/* Górna karta podsumowania */}
      <section className="rounded-xl border border-zinc-200 bg-white p-5 dark:border-zinc-800 dark:bg-zinc-900/70">
        <div className="flex flex-col lg:flex-row lg:items-center lg:justify-between gap-4 border-b border-zinc-200 dark:border-zinc-800 pb-4">
          <div className="space-y-1.5">
            <div className="flex flex-wrap items-center gap-3">
              <VerdictBadge status={submission.status} size="lg" />
              <h1 className="text-lg font-bold tracking-tight text-zinc-900 dark:text-zinc-100">
                Zgłoszenie #{submission.id} ·{" "}
                <span className="font-normal text-zinc-600 dark:text-zinc-300">
                  {formatHeadlineVerdict(submission.status, tests)}
                </span>
              </h1>
            </div>

            <div className="flex flex-wrap items-center gap-2 text-xs text-zinc-500 dark:text-zinc-400">
              <span>Zadanie:</span>
              <Link
                to={submissionProblemPath(submission)}
                className="font-medium text-sky-600 hover:underline dark:text-sky-400"
              >
                #{submission.problem_id} · {submission.problem_title}
              </Link>
              <span>·</span>
              <span className="font-mono">
                {new Date(submission.created_at).toLocaleString("pl-PL")}
              </span>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2.5">
            <Link
              to={submissionProblemPath(submission)}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 transition-colors"
            >
              <ArrowLeft className="h-3.5 w-3.5" />
              <span>Wróć do zadania</span>
            </Link>

            <button
              type="button"
              onClick={handleCopyToEditor}
              className="inline-flex items-center gap-1.5 rounded-lg bg-sky-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-sky-500 cursor-pointer transition-colors"
            >
              <FileEdit className="h-3.5 w-3.5" />
              <span>Skopiuj kod do edytora</span>
            </button>
          </div>
        </div>

        <div className="mt-4 grid grid-cols-2 sm:grid-cols-4 gap-4 text-xs">
          <div>
            <span className="block text-zinc-500 dark:text-zinc-400">
              Maksymalny czas
            </span>
            <span className="mt-0.5 block font-mono text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              {maxTimeMs !== null && maxTimeMs !== undefined
                ? `${maxTimeMs} ms / ${timeLimitMs} ms`
                : "—"}
            </span>
          </div>

          <div>
            <span className="block text-zinc-500 dark:text-zinc-400">
              Maksymalna pamięć
            </span>
            <span className="mt-0.5 block font-mono text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              {formatMemoryDetailed(submission.memory_kb)}
            </span>
          </div>

          <div>
            <span className="block text-zinc-500 dark:text-zinc-400">
              Wynik punktowy
            </span>
            <span className="mt-0.5 block font-mono text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              {submission.score !== null && submission.max_score !== null
                ? `${submission.score} / ${submission.max_score} pkt`
                : "—"}
            </span>
          </div>

          <div>
            <span className="block text-zinc-500 dark:text-zinc-400">
              Testy zaliczone
            </span>
            <span className="mt-0.5 block font-mono text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              {tests.filter((t) => t.status === "OK").length} / {tests.length}
            </span>
          </div>
        </div>
      </section>

      {/* Sekcja Błędu Kompilacji (widoczna przy CE) */}
      {submission.status === "CE" && (
        <section className="overflow-hidden rounded-xl border border-violet-500/35 bg-zinc-950">
          <div className="flex items-center gap-2 border-b border-zinc-800 bg-zinc-900 px-4 py-2.5 text-xs font-semibold text-violet-300">
            <Terminal className="h-4 w-4" />
            <span>Wyjście kompilatora (Błąd kompilacji)</span>
          </div>
          <pre className="p-4 text-xs leading-relaxed text-zinc-100 overflow-x-auto whitespace-pre-wrap">
            {submission.compiler_output || "Brak szczegółowego komunikatu kompilatora."}
          </pre>
        </section>
      )}

      {/* Tabela Wyników Testów (widoczna dla pozostałych statusów) */}
      {submission.status !== "CE" && (
        <section className="overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900/70">
          <div className="flex items-center justify-between border-b border-zinc-200 bg-zinc-50 px-4 py-3 dark:border-zinc-800 dark:bg-zinc-900">
            <h2 className="text-sm font-semibold text-zinc-900 dark:text-zinc-100">
              Wyniki poszczególnych testów
            </h2>
            {isInProgress && (
              <span className="text-xs font-medium text-blue-600 dark:text-blue-400 animate-pulse">
                Odświeżanie wyników na żywo...
              </span>
            )}
          </div>

          {tests.length === 0 ? (
            <div className="px-4 py-8 text-center text-sm text-zinc-500 dark:text-zinc-400">
              {isInProgress
                ? "Trwa przygotowanie i wykonywanie testów w piaskownicy isolate..."
                : "Brak zapisanych wyników testów dla tego zgłoszenia."}
            </div>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-left text-sm">
                <thead className="border-b border-zinc-200 bg-zinc-50/70 text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:border-zinc-800 dark:bg-zinc-900/60 dark:text-zinc-400">
                  <tr>
                    <th className="px-4 py-2.5 w-44">Test</th>
                    <th className="px-4 py-2.5 w-36">Status</th>
                    <th className="px-4 py-2.5">Czas (względem limitu {timeLimitMs} ms)</th>
                    <th className="px-4 py-2.5 w-44 text-right">Pamięć</th>
                    <th className="px-4 py-2.5 w-28 text-right">Punkty</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-zinc-200/80 dark:divide-zinc-800/80">
                  {tests.map((tr) => {
                    const tMs = tr.time_ms ?? tr.execution_time_ms;
                    const ratio =
                      tMs !== null && tMs !== undefined
                        ? Math.min(1, Math.max(0.02, tMs / timeLimitMs))
                        : 0;

                    return (
                      <tr
                        key={tr.test_case_id}
                        className="hover:bg-zinc-50 dark:hover:bg-zinc-800/40 transition-colors"
                      >
                        <td className="px-4 py-3 align-top">
                          <div className="font-mono text-xs font-semibold text-zinc-900 dark:text-zinc-100">
                            Test #{tr.ordinal}
                          </div>
                          <div className="text-[11px] text-zinc-500 dark:text-zinc-400">
                            {tr.test_name}
                          </div>
                          {tr.diagnostic && (
                            <div className="mt-1 rounded border border-pink-500/30 bg-pink-500/10 px-2 py-0.5 font-mono text-[11px] text-pink-700 dark:text-pink-300 inline-block">
                              {tr.diagnostic}
                            </div>
                          )}
                        </td>

                        <td className="px-4 py-3 align-top">
                          <VerdictBadge status={tr.status} />
                        </td>

                        <td className="px-4 py-3 align-middle">
                          <div className="flex items-center gap-3 max-w-md">
                            <span className="w-16 shrink-0 font-mono text-xs text-zinc-800 dark:text-zinc-200">
                              {tMs !== null && tMs !== undefined ? `${tMs} ms` : "—"}
                            </span>
                            <div className="h-2 flex-1 overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
                              <div
                                className={`h-full rounded-full transition-all ${barColor(
                                  tr.status,
                                  ratio
                                )}`}
                                style={{ width: `${Math.round(ratio * 100)}%` }}
                              />
                            </div>
                          </div>
                        </td>

                        <td className="px-4 py-3 text-right font-mono text-xs text-zinc-700 dark:text-zinc-300 align-top">
                          {formatMemoryDetailed(tr.memory_kb)}
                        </td>

                        <td className="px-4 py-3 text-right font-mono text-xs text-zinc-800 dark:text-zinc-200 align-top">
                          {tr.points} / {tr.max_points}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}

      {/* Zwijany podgląd wysłanego kodu źródłowego */}
      <section className="overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900/70">
        <div className="flex items-center justify-between border-b border-zinc-200 bg-zinc-50 px-4 py-2.5 dark:border-zinc-800 dark:bg-zinc-900">
          <button
            type="button"
            onClick={() => setCodeExpanded((prev) => !prev)}
            className="inline-flex items-center gap-2 text-sm font-semibold text-zinc-900 dark:text-zinc-100 cursor-pointer"
          >
            {codeExpanded ? (
              <ChevronDown className="h-4 w-4 text-zinc-500" />
            ) : (
              <ChevronRight className="h-4 w-4 text-zinc-500" />
            )}
            <Code2 className="h-4 w-4 text-sky-600 dark:text-sky-400" />
            <span>Wysłany kod źródłowy</span>
          </button>

          <button
            type="button"
            onClick={() => void handleCopyRawCode()}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 cursor-pointer transition-colors"
          >
            {copiedCode ? (
              <>
                <Check className="h-3.5 w-3.5 text-emerald-500" />
                <span>Skopiowano</span>
              </>
            ) : (
              <>
                <Copy className="h-3.5 w-3.5" />
                <span>Kopiuj kod</span>
              </>
            )}
          </button>
        </div>

        {codeExpanded && (
          <div className="overflow-x-auto bg-zinc-950 p-4">
            <pre className="text-xs leading-relaxed text-zinc-100">
              {submission.source_code.split("\n").map((line, i) => (
                <div key={i} className="table-row">
                  <span className="table-cell select-none pr-4 text-right text-zinc-600">
                    {i + 1}
                  </span>
                  <span className="table-cell whitespace-pre">{line}</span>
                </div>
              ))}
            </pre>
          </div>
        )}
      </section>
    </div>
  );
}
