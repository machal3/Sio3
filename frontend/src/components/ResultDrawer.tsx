import { ArrowUpRight, X } from "lucide-react";
import { Link } from "react-router-dom";
import { formatMemoryMb } from "../storage";
import { groupLabel, groupTestResults } from "../testGroups";
import type { SubmissionDetail, VerdictStatus } from "../types";
import { VerdictBadge, formatHeadlineVerdict } from "./VerdictBadge";

interface ResultDrawerProps {
  submission: SubmissionDetail | null;
  loading: boolean;
  onClose: () => void;
}

function tileClasses(status: VerdictStatus): string {
  switch (status) {
    case "OK":
      return "border-emerald-700/25 bg-emerald-600/8 text-emerald-900 dark:border-emerald-400/25 dark:bg-emerald-400/8 dark:text-emerald-300";
    case "WA":
      return "border-red-700/25 bg-red-600/8 text-red-900 dark:border-red-400/25 dark:bg-red-400/8 dark:text-red-300";
    case "TLE":
    case "MLE":
      return "border-amber-700/30 bg-amber-500/10 text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/8 dark:text-amber-300";
    case "RE":
      return "border-orange-700/25 bg-orange-600/8 text-orange-900 dark:border-orange-400/25 dark:bg-orange-400/8 dark:text-orange-300";
    case "CE":
      return "border-stone-500/30 bg-stone-500/10 text-stone-800 dark:border-stone-400/25 dark:bg-stone-400/10 dark:text-stone-300";
    default:
      return "border-line bg-surface text-ink-soft";
  }
}

export function ResultDrawer({
  submission,
  loading,
  onClose,
}: ResultDrawerProps) {
  if (!submission && !loading) {
    return null;
  }

  const tests =
    submission?.submission_results ?? submission?.test_results ?? [];
  const status = submission?.status ?? "PENDING";
  const isRunning =
    status === "PENDING" || status === "QUEUED" || status === "RUNNING";

  return (
    <div className="flex max-h-60 flex-col border-b border-line bg-code-bg">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-line px-3.5 py-2">
        <div
          role="status"
          className="flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1"
        >
          {submission ? (
            <>
              <VerdictBadge status={status} size="sm" />
              <span className="truncate text-xs font-medium text-ink">
                {formatHeadlineVerdict(status, tests)}
              </span>

              <div className="hidden sm:flex items-center gap-3 font-mono text-[11px] text-ink-muted tabular-nums">
                {submission.score !== null && submission.max_score !== null && (
                  <span>
                    <strong className="font-medium text-ink">
                      {submission.score}/{submission.max_score}
                    </strong>{" "}
                    pkt
                  </span>
                )}
                {submission.time_ms !== null && (
                  <span>{submission.time_ms} ms</span>
                )}
                {submission.memory_kb !== null && (
                  <span>{formatMemoryMb(submission.memory_kb)}</span>
                )}
              </div>
            </>
          ) : (
            <span className="inline-flex items-center gap-2 text-xs font-medium text-ink-soft">
              <span className="size-1.5 rounded-full bg-accent animate-pulse" />
              <span>Wysyłanie…</span>
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {submission && (
            <Link
              to={`/submissions/${submission.id}`}
              className="inline-flex items-center gap-1 rounded px-2 py-0.5 font-mono text-[11px] font-medium text-accent transition-colors hover:bg-accent-soft"
            >
              <span>#{submission.id}</span>
              <ArrowUpRight className="size-3" />
            </Link>
          )}
          <button
            type="button"
            onClick={onClose}
            className="inline-flex size-6 cursor-pointer items-center justify-center rounded text-ink-muted transition-colors hover:bg-subtle hover:text-ink"
            title="Ukryj panel wyniku"
            aria-label="Ukryj panel wyniku"
          >
            <X className="size-3.5" />
          </button>
        </div>
      </div>

      {(tests.length > 0 ||
        (status === "CE" && submission?.compiler_output) ||
        (isRunning && tests.length === 0 && submission)) && (
        <div className="overflow-y-auto px-3.5 py-2.5 space-y-2.5">
          {isRunning && tests.length === 0 && submission && (
            <div className="flex items-center gap-2 text-xs text-ink-muted">
              <span className="size-1.5 rounded-full bg-accent animate-ping" />
              <span>Trwa kompilacja i uruchamianie testów…</span>
            </div>
          )}

          {status === "CE" && submission?.compiler_output && (
            <pre className="max-h-32 overflow-auto whitespace-pre-wrap rounded border border-line bg-surface p-2.5 text-[11px] leading-relaxed text-ink">
              {submission.compiler_output}
            </pre>
          )}

          {tests.length > 0 && (
            <div className="grid grid-cols-2 gap-1.5 sm:grid-cols-4">
              {groupTestResults(tests).map((g) => {
                const single = g.tests.length === 1;
                const tc = g.tests[0];
                return (
                  <div
                    key={`${g.number}-${tc.test_case_id}`}
                    className={`flex items-center justify-between gap-2 rounded border px-2.5 py-1 font-mono text-[11px] tabular-nums ${tileClasses(
                      g.status
                    )}`}
                    title={
                      single
                        ? tc.diagnostic ?? tc.test_name
                        : `${groupLabel(g.number)}: ${g.tests.length} testów, najdłużej ${g.maxTimeMs ?? "—"} ms`
                    }
                  >
                    <span className="truncate font-semibold">
                      {single ? `#${tc.ordinal}` : g.number === 0 ? "Przykł." : `Gr. ${g.number}`}{" "}
                      {g.status}
                    </span>
                    <span className="shrink-0 opacity-75">
                      {g.maxPoints > 0
                        ? `${g.points}/${g.maxPoints}`
                        : g.maxTimeMs !== null
                          ? `${g.maxTimeMs} ms`
                          : "—"}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
