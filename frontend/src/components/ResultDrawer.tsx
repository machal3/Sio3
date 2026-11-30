import { ArrowRight, ChevronDown } from "lucide-react";
import { Link } from "react-router-dom";
import { formatMemoryMb } from "../storage";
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
      return "border-emerald-500/35 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300";
    case "WA":
      return "border-red-500/35 bg-red-500/10 text-red-700 dark:text-red-300";
    case "TLE":
    case "MLE":
      return "border-amber-500/40 bg-amber-500/10 text-amber-800 dark:text-amber-300";
    case "RE":
      return "border-pink-500/40 bg-pink-500/10 text-pink-700 dark:text-pink-300";
    case "CE":
      return "border-violet-500/40 bg-violet-500/10 text-violet-700 dark:text-violet-300";
    default:
      return "border-zinc-300 bg-zinc-100 text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-300";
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

  const tests = submission?.submission_results ?? submission?.test_results ?? [];
  const status = submission?.status ?? "PENDING";
  const isRunning =
    status === "PENDING" || status === "QUEUED" || status === "RUNNING";

  return (
    <div className="border-b border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-900/95 max-h-64 flex flex-col">
      <div className="flex items-center justify-between gap-3 border-b border-zinc-200/80 dark:border-zinc-800 px-4 py-2.5">
        <div role="status" className="flex flex-wrap items-center gap-2.5 min-w-0">
          {submission ? (
            <>
              <VerdictBadge status={status} size="sm" />
              <span className="text-xs sm:text-sm font-semibold text-zinc-900 dark:text-zinc-100 truncate">
                {formatHeadlineVerdict(status, tests)}
              </span>
            </>
          ) : (
            <span className="text-xs font-medium text-sky-600 dark:text-sky-400 animate-pulse">
              Wysyłanie i inicjalizacja piaskownicy...
            </span>
          )}
        </div>

        <div className="flex items-center gap-3 shrink-0">
          {submission && (
            <Link
              to={`/submissions/${submission.id}`}
              className="inline-flex items-center gap-1 text-xs font-medium text-sky-600 hover:text-sky-500 dark:text-sky-400 dark:hover:text-sky-300"
            >
              <span>Otwórz pełny raport</span>
              <ArrowRight className="h-3.5 w-3.5" />
            </Link>
          )}
          <button
            type="button"
            onClick={onClose}
            className="rounded p-1 text-zinc-500 hover:bg-zinc-200/70 hover:text-zinc-800 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-zinc-200 cursor-pointer"
            title="Ukryj szufladę wyniku"
          >
            <ChevronDown className="h-4 w-4" />
          </button>
        </div>
      </div>

      <div className="overflow-y-auto px-4 py-3 space-y-3">
        {submission && (
          <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-xs text-zinc-600 dark:text-zinc-400 font-mono">
            <span>Zgłoszenie #{submission.id}</span>
            <span>
              Czas:{" "}
              <strong className="text-zinc-900 dark:text-zinc-200">
                {submission.time_ms !== null ? `${submission.time_ms} ms` : "—"}
              </strong>
            </span>
            <span>
              Pamięć:{" "}
              <strong className="text-zinc-900 dark:text-zinc-200">
                {formatMemoryMb(submission.memory_kb)}
              </strong>
            </span>
            {submission.score !== null && submission.max_score !== null && (
              <span>
                Wynik:{" "}
                <strong className="text-zinc-900 dark:text-zinc-200">
                  {submission.score} / {submission.max_score} pkt
                </strong>
              </span>
            )}
          </div>
        )}

        {isRunning && tests.length === 0 && (
          <div className="flex items-center gap-2 text-xs text-blue-600 dark:text-blue-300">
            <span className="h-2 w-2 rounded-full bg-blue-500 animate-ping" />
            <span>Kompilacja i uruchamianie testów w sandboksie isolate...</span>
          </div>
        )}

        {status === "CE" && submission?.compiler_output && (
          <pre className="max-h-28 overflow-auto rounded-md bg-zinc-950 p-2.5 text-[11px] leading-relaxed text-zinc-200 border border-zinc-800 whitespace-pre-wrap">
            {submission.compiler_output}
          </pre>
        )}

        {tests.length > 0 && (
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2">
            {tests.map((tc) => (
              <div
                key={tc.test_case_id}
                className={`rounded-md border px-2.5 py-1.5 font-mono text-xs flex items-center justify-between ${tileClasses(
                  tc.status
                )}`}
                title={tc.diagnostic ?? tc.test_name}
              >
                <span className="font-semibold">
                  #{tc.ordinal} {tc.status}
                </span>
                <span className="text-[11px] opacity-80">
                  {tc.time_ms !== null ? `${tc.time_ms}ms` : "—"}
                </span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
