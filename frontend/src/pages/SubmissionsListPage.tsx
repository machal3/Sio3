import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { submissionProblemPath } from "../navigation";
import { fetchSubmissions } from "../api";
import { VerdictBadge } from "../components/VerdictBadge";
import { formatMemoryMb, recordSubmissionEvaluated } from "../storage";
import type { SubmissionSummary } from "../types";

export function SubmissionsListPage() {
  const navigate = useNavigate();
  const [submissions, setSubmissions] = useState<SubmissionSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadList = useCallback(async (silent = false) => {
    if (!silent) setRefreshing(true);
    try {
      const items = await fetchSubmissions(undefined, 50);
      setSubmissions(items);
      for (const item of items) {
        recordSubmissionEvaluated(item.problem_id, item.id, item.status);
      }
      setError(null);
    } catch (err: unknown) {
      if (err instanceof Error) {
        setError(err.message);
      }
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void loadList(false);
  }, [loadList]);

  const hasActiveRun = submissions.some(
    (s) =>
      s.status === "PENDING" || s.status === "QUEUED" || s.status === "RUNNING"
  );

  useEffect(() => {
    if (!hasActiveRun) return;
    const timer = window.setInterval(() => {
      void loadList(true);
    }, 1000);
    return () => window.clearInterval(timer);
  }, [hasActiveRun, loadList]);

  return (
    <div className="mx-auto w-full max-w-7xl px-4 py-6 sm:px-6 space-y-5">
      <div className="flex items-center justify-between gap-3">
        <div>
          <h1 className="text-xl font-bold tracking-tight text-zinc-900 dark:text-zinc-100">
            Ostatnie zgłoszenia
          </h1>
          <p className="text-xs text-zinc-500 dark:text-zinc-400 mt-0.5">
            Lista 50 najnowszych zgłoszeń w systemie{hasActiveRun ? " · automatyczne odświeżanie aktywne" : ""}.
          </p>
        </div>

        <button
          type="button"
          onClick={() => void loadList(false)}
          disabled={refreshing}
          className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-60 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 cursor-pointer transition-colors"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${refreshing ? "animate-spin" : ""}`} />
          <span>Odśwież</span>
        </button>
      </div>

      {error && (
        <div className="rounded-lg border border-red-500/40 bg-red-500/10 px-4 py-3 text-sm text-red-700 dark:text-red-300">
          {error}
        </div>
      )}

      <div className="overflow-hidden rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-900/70">
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-zinc-200 bg-zinc-50 text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400">
              <tr>
                <th className="px-4 py-3 w-28">ID zgłoszenia</th>
                <th className="px-4 py-3">Zadanie</th>
                <th className="px-4 py-3 w-40">Werdykt</th>
                <th className="px-4 py-3 w-28 text-right">Czas</th>
                <th className="px-4 py-3 w-28 text-right">Pamięć</th>
                <th className="px-4 py-3 w-48 text-right">Data wysłania</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-zinc-200/80 dark:divide-zinc-800/80">
              {loading ? (
                <tr>
                  <td
                    colSpan={6}
                    className="px-4 py-8 text-center text-sm text-zinc-500 dark:text-zinc-400"
                  >
                    Ładowanie historii zgłoszeń...
                  </td>
                </tr>
              ) : submissions.length === 0 ? (
                <tr>
                  <td
                    colSpan={6}
                    className="px-4 py-8 text-center text-sm text-zinc-500 dark:text-zinc-400"
                  >
                    Brak zgłoszeń w systemie.
                  </td>
                </tr>
              ) : (
                submissions.map((sub) => {
                  const timeMs = sub.time_ms ?? sub.execution_time_ms;
                  return (
                    <tr
                      key={sub.id}
                      onClick={() => navigate(`/submissions/${sub.id}`)}
                      className="cursor-pointer hover:bg-zinc-50 dark:hover:bg-zinc-800/50 transition-colors"
                    >
                      <td className="px-4 py-3 font-mono text-xs font-semibold text-sky-600 dark:text-sky-400">
                        #{sub.id}
                      </td>

                      <td className="px-4 py-3">
                        <Link
                          to={submissionProblemPath(sub)}
                          onClick={(e) => e.stopPropagation()}
                          className="font-medium text-zinc-900 hover:text-sky-600 dark:text-zinc-100 dark:hover:text-sky-400"
                        >
                          #{sub.problem_id} · {sub.problem_title}
                        </Link>
                      </td>

                      <td className="px-4 py-3">
                        <VerdictBadge status={sub.status} />
                      </td>

                      <td className="px-4 py-3 text-right font-mono text-xs text-zinc-700 dark:text-zinc-300">
                        {timeMs !== null && timeMs !== undefined
                          ? `${timeMs} ms`
                          : "—"}
                      </td>

                      <td className="px-4 py-3 text-right font-mono text-xs text-zinc-700 dark:text-zinc-300">
                        {formatMemoryMb(sub.memory_kb)}
                      </td>

                      <td className="px-4 py-3 text-right font-mono text-xs text-zinc-500 dark:text-zinc-400">
                        {new Date(sub.created_at).toLocaleString("pl-PL")}
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
}
