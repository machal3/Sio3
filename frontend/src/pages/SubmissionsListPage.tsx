import { RefreshCw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { fetchSubmissions } from "../api";
import { VerdictBadge } from "../components/VerdictBadge";
import { getLanguageMeta } from "../languages";
import { submissionProblemPath } from "../navigation";
import { scoreBadgeMeta } from "../scoreBadge";
import {
  formatCompactTimestamp,
  formatMemoryMb,
  recordSubmissionEvaluated,
} from "../storage";
import type { GroupSummary, SubmissionSummary } from "../types";

export function SubmissionsListPage({
  loggedIn = true,
  group,
  groupsLoading = false,
}: {
  loggedIn?: boolean;
  group?: GroupSummary;
  groupsLoading?: boolean;
}) {
  const navigate = useNavigate();
  const [submissions, setSubmissions] = useState<SubmissionSummary[]>([]);
  const [loading, setLoading] = useState(loggedIn);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const groupId = group?.id;

  const loadList = useCallback(
    async (silent = false) => {
      if (!loggedIn) {
        setSubmissions([]);
        setLoading(false);
        setRefreshing(false);
        return;
      }
      if (groupsLoading) {
        setLoading(true);
        return;
      }
      if (groupId === undefined) {
        setSubmissions([]);
        setLoading(false);
        setRefreshing(false);
        return;
      }
      if (!silent) setRefreshing(true);
      try {
        const items = await fetchSubmissions(undefined, 50, undefined, groupId);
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
    },
    [loggedIn, groupsLoading, groupId]
  );

  useEffect(() => {
    setSubmissions([]);
    setLoading(loggedIn);
    void loadList(false);
  }, [loadList, loggedIn]);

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
    <section className="mx-auto w-full max-w-6xl space-y-4 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <h1 className="text-xl sm:text-2xl font-semibold tracking-tight text-ink">
            Moje zgłoszenia
          </h1>
          {hasActiveRun && (
            <span
              title="Trwa ocenianie zgłoszeń"
              className="inline-flex size-2 rounded-full bg-accent animate-pulse"
            />
          )}
        </div>

        {loggedIn && (
          <button
            type="button"
            onClick={() => void loadList(false)}
            disabled={refreshing}
            className="btn-secondary !h-8 !px-2.5 !text-xs"
          >
            <RefreshCw
              className={`size-3.5 text-ink-muted ${
                refreshing ? "animate-spin" : ""
              }`}
            />
            <span className="hidden sm:inline">Odśwież</span>
          </button>
        )}
      </header>

      {error && (
        <div
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 px-4 py-3 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </div>
      )}

      <div className="sheet overflow-hidden">
        <div className="overflow-x-auto">
          <table className="w-full text-left text-sm">
            <thead className="border-b border-line bg-code-bg text-[11px] font-semibold uppercase tracking-wider text-ink-muted">
              <tr>
                <th className="w-20 px-4 py-2.5">#</th>
                <th className="px-4 py-2.5">Zadanie</th>
                <th className="w-24 px-4 py-2.5">Język</th>
                <th className="w-32 px-4 py-2.5">Status</th>
                <th className="w-28 px-4 py-2.5 text-right">Punkty</th>
                <th className="w-24 px-4 py-2.5 text-right">Czas</th>
                <th className="w-28 px-4 py-2.5 text-right">Pamięć</th>
                <th className="w-40 px-4 py-2.5 text-right">Wysłano</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line tabular-nums">
              {loading ? (
                <tr>
                  <td
                    colSpan={8}
                    className="px-4 py-10 text-center text-sm text-ink-muted"
                  >
                    Ładowanie…
                  </td>
                </tr>
              ) : !loggedIn ? (
                <tr>
                  <td
                    colSpan={8}
                    className="px-4 py-10 text-center text-sm text-ink-muted"
                  >
                    Zaloguj się, aby zobaczyć swoje zgłoszenia.
                  </td>
                </tr>
              ) : !group ? (
                <tr>
                  <td
                    colSpan={8}
                    className="px-4 py-10 text-center text-sm text-ink-muted"
                  >
                    Wybierz grupę, aby zobaczyć swoje zgłoszenia.
                  </td>
                </tr>
              ) : submissions.length === 0 ? (
                <tr>
                  <td
                    colSpan={8}
                    className="px-4 py-10 text-center text-sm text-ink-muted"
                  >
                    Brak zgłoszeń w tej grupie.
                  </td>
                </tr>
              ) : (
                submissions.map((sub) => {
                  const timeMs = sub.time_ms ?? sub.execution_time_ms;
                  const scoreMeta = scoreBadgeMeta(sub.score, sub.max_score, {
                    showMax: true,
                  });

                  return (
                    <tr
                      key={sub.id}
                      tabIndex={0}
                      onClick={() => navigate(`/submissions/${sub.id}`)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          navigate(`/submissions/${sub.id}`);
                        }
                      }}
                      className="cursor-pointer transition-colors hover:bg-subtle/45 focus-visible:bg-subtle/60 focus-visible:outline-none"
                    >
                      <td className="px-4 py-2.5 font-mono text-xs font-medium text-ink-soft">
                        #{sub.id}
                      </td>

                      <td className="px-4 py-2.5">
                        <Link
                          to={submissionProblemPath(sub)}
                          onClick={(e) => e.stopPropagation()}
                          className="font-medium text-ink transition-colors hover:text-accent"
                        >
                          {sub.problem_title}
                        </Link>
                      </td>

                      <td className="px-4 py-2.5 font-mono text-xs text-ink-soft">
                        {getLanguageMeta(sub.language).shortLabel}
                      </td>

                      <td className="px-4 py-2.5">
                        <VerdictBadge status={sub.status} />
                      </td>

                      <td className="px-4 py-2.5 text-right">
                        <span
                          title={scoreMeta.title}
                          className={`inline-flex h-7 min-w-14 items-center justify-center rounded-md border px-2 font-mono text-xs font-semibold tabular-nums leading-none ${scoreMeta.classes}`}
                        >
                          {scoreMeta.label}
                        </span>
                      </td>

                      <td className="px-4 py-2.5 text-right font-mono text-xs text-ink-soft">
                        {timeMs !== null && timeMs !== undefined
                          ? `${timeMs} ms`
                          : "—"}
                      </td>

                      <td className="px-4 py-2.5 text-right font-mono text-xs text-ink-soft">
                        {formatMemoryMb(sub.memory_kb)}
                      </td>

                      <td className="px-4 py-2.5 text-right font-mono text-xs text-ink-muted">
                        <time
                          dateTime={sub.created_at}
                          title={new Date(sub.created_at).toLocaleString("pl-PL")}
                        >
                          {formatCompactTimestamp(sub.created_at)}
                        </time>
                      </td>
                    </tr>
                  );
                })
              )}
            </tbody>
          </table>
        </div>
      </div>
    </section>
  );
}
