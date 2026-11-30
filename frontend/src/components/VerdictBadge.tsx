import type { VerdictStatus } from "../types";

interface VerdictBadgeProps {
  status: VerdictStatus;
  showDescription?: boolean;
}

const VERDICT_META: Record<
  string,
  { label: string; desc: string; classes: string; pulse?: boolean }
> = {
  PENDING: {
    label: "PENDING",
    desc: "Oczekuje w kolejce",
    classes: "bg-sky-500/15 text-sky-300 border-sky-500/35",
    pulse: true,
  },
  RUNNING: {
    label: "RUNNING",
    desc: "W trakcie wykonywania w isolate",
    classes: "bg-blue-500/20 text-blue-300 border-blue-400/40",
    pulse: true,
  },
  OK: {
    label: "OK",
    desc: "Zaakceptowano",
    classes: "bg-emerald-500/15 text-emerald-300 border-emerald-500/35",
  },
  WA: {
    label: "WA",
    desc: "Błędna odpowiedź",
    classes: "bg-rose-500/15 text-rose-300 border-rose-500/35",
  },
  TLE: {
    label: "TLE",
    desc: "Przekroczono limit czasu",
    classes: "bg-amber-500/15 text-amber-300 border-amber-500/35",
  },
  MLE: {
    label: "MLE",
    desc: "Przekroczono limit pamięci (cgroup OOM)",
    classes: "bg-purple-500/15 text-purple-300 border-purple-500/35",
  },
  RE: {
    label: "RE",
    desc: "Błąd wykonania (sygnał / kod != 0)",
    classes: "bg-orange-500/15 text-orange-300 border-orange-500/35",
  },
  CE: {
    label: "CE",
    desc: "Błąd kompilacji g++",
    classes: "bg-red-500/15 text-red-300 border-red-500/35",
  },
  SE: {
    label: "SE",
    desc: "Błąd wewnętrzny sędziego",
    classes: "bg-slate-600/30 text-slate-300 border-slate-500/40",
  },
};

export function VerdictBadge({ status, showDescription = false }: VerdictBadgeProps) {
  const meta = VERDICT_META[status] ?? {
    label: status,
    desc: status,
    classes: "bg-slate-700/40 text-slate-200 border-slate-600",
  };

  return (
    <span className="inline-flex items-center gap-2">
      <span
        title={meta.desc}
        className={`inline-flex items-center gap-1.5 rounded-md border px-2.5 py-0.5 text-xs font-semibold tracking-wide font-mono ${meta.classes}`}
      >
        {meta.pulse && (
          <span className="h-1.5 w-1.5 rounded-full bg-current animate-ping" />
        )}
        {meta.label}
      </span>
      {showDescription && (
        <span className="text-xs text-slate-400">{meta.desc}</span>
      )}
    </span>
  );
}
