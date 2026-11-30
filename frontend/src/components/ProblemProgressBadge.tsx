import { CheckCircle2, Clock } from "lucide-react";
import type { LocalProblemState } from "../storage";

export function ProblemProgressBadge({ state }: { state: LocalProblemState | null }) {
  if (state === "solved") {
    return (
      <span className="inline-flex items-center gap-1.5 rounded-full border border-emerald-500/35 bg-emerald-500/12 px-2.5 py-0.5 text-xs font-medium text-emerald-700 dark:text-emerald-300">
        <CheckCircle2 className="h-3.5 w-3.5" />
        <span>Rozwiązane</span>
      </span>
    );
  }
  if (state === "attempted") {
    return (
      <span className="inline-flex items-center gap-1.5 rounded-full border border-amber-500/40 bg-amber-500/12 px-2.5 py-0.5 text-xs font-medium text-amber-800 dark:text-amber-300">
        <Clock className="h-3.5 w-3.5" />
        <span>Próbowano</span>
      </span>
    );
  }
  return null;
}
