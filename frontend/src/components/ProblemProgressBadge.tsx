import { Check } from "lucide-react";
import type { LocalProblemState } from "../storage";

export function ProblemProgressBadge({
  state,
  compact = false,
}: {
  state: LocalProblemState | null;
  compact?: boolean;
}) {
  if (state === "solved") {
    if (compact) {
      return (
        <span
          title="Rozwiązane"
          aria-label="Rozwiązane"
          className="inline-flex size-4 shrink-0 items-center justify-center rounded-full bg-emerald-600/15 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300"
        >
          <Check className="size-3 stroke-[2.5]" />
        </span>
      );
    }
    return (
      <span className="inline-flex items-center gap-1 rounded border border-emerald-700/25 bg-emerald-600/10 px-2 py-0.5 text-[11px] font-medium text-emerald-800 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-300">
        <Check className="size-3 stroke-[2.5]" />
        <span>Rozwiązane</span>
      </span>
    );
  }
  if (state === "attempted") {
    if (compact) {
      return (
        <span
          title="Próbowano"
          aria-label="Próbowano"
          className="inline-flex size-4 shrink-0 items-center justify-center"
        >
          <span className="size-2 rounded-full bg-amber-500 dark:bg-amber-400" />
        </span>
      );
    }
    return (
      <span className="inline-flex items-center gap-1.5 rounded border border-amber-700/25 bg-amber-500/10 px-2 py-0.5 text-[11px] font-medium text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/10 dark:text-amber-300">
        <span className="size-1.5 rounded-full bg-amber-600 dark:bg-amber-400" />
        <span>W toku</span>
      </span>
    );
  }
  if (compact) {
    return (
      <span
        aria-hidden="true"
        className="inline-flex size-4 shrink-0 items-center justify-center"
      >
        <span className="size-1.5 rounded-full bg-line-strong" />
      </span>
    );
  }
  return null;
}
