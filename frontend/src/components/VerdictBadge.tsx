import type { TestResult, VerdictStatus } from "../types";

interface VerdictBadgeProps {
  status: VerdictStatus;
  size?: "sm" | "md" | "lg";
  showLabel?: boolean;
}

interface VerdictMeta {
  short: string;
  label: string;
  classes: string;
  pulse?: boolean;
}

export function getVerdictMeta(status: VerdictStatus): VerdictMeta {
  switch (status) {
    case "OK":
      return {
        short: "OK",
        label: "Zaakceptowano",
        classes:
          "border-emerald-500/35 bg-emerald-500/12 text-emerald-700 dark:text-emerald-300",
      };
    case "WA":
      return {
        short: "WA",
        label: "Błędna odpowiedź",
        classes:
          "border-red-500/35 bg-red-500/12 text-red-700 dark:text-red-300",
      };
    case "TLE":
      return {
        short: "TLE",
        label: "Przekroczono limit czasu",
        classes:
          "border-amber-500/40 bg-amber-500/12 text-amber-800 dark:text-amber-300",
      };
    case "MLE":
      return {
        short: "MLE",
        label: "Przekroczono limit pamięci",
        classes:
          "border-amber-500/40 bg-amber-500/12 text-amber-800 dark:text-amber-300",
      };
    case "CE":
      return {
        short: "CE",
        label: "Błąd kompilacji",
        classes:
          "border-violet-500/40 bg-violet-500/12 text-violet-700 dark:text-violet-300",
      };
    case "RE":
      return {
        short: "RE",
        label: "Błąd wykonania",
        classes:
          "border-pink-500/40 bg-pink-500/12 text-pink-700 dark:text-pink-300",
      };
    case "PENDING":
    case "QUEUED":
      return {
        short: status,
        label: "W kolejce",
        classes:
          "border-sky-500/40 bg-sky-500/12 text-sky-700 dark:text-sky-300",
        pulse: true,
      };
    case "RUNNING":
      return {
        short: "RUNNING",
        label: "Sprawdzanie",
        classes:
          "border-blue-500/45 bg-blue-500/15 text-blue-700 dark:text-blue-300",
        pulse: true,
      };
    case "SE":
      return {
        short: "SE",
        label: "Błąd systemu",
        classes:
          "border-zinc-400/40 bg-zinc-500/15 text-zinc-700 dark:text-zinc-300",
      };
    default:
      return {
        short: status,
        label: status,
        classes:
          "border-zinc-300 bg-zinc-100 text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-300",
      };
  }
}

export function formatHeadlineVerdict(
  status: VerdictStatus,
  tests: TestResult[]
): string {
  const meta = getVerdictMeta(status);
  if (status === "OK") {
    return "OK — Zaakceptowano";
  }
  if (status === "CE") {
    return "CE — Błąd kompilacji";
  }
  if (status === "PENDING" || status === "QUEUED") {
    return "Oczekiwanie w kolejce...";
  }
  if (status === "RUNNING") {
    return "RUNNING — Trwa wykonywanie testów...";
  }

  const firstFailed = tests.find((t) => t.status !== "OK");
  if (firstFailed) {
    return `${meta.short} — ${meta.label} na teście #${firstFailed.ordinal}`;
  }
  return `${meta.short} — ${meta.label}`;
}

export function VerdictBadge({
  status,
  size = "md",
  showLabel = false,
}: VerdictBadgeProps) {
  const meta = getVerdictMeta(status);

  const sizeClasses =
    size === "lg"
      ? "px-3 py-1 text-sm gap-2"
      : size === "sm"
      ? "px-1.5 py-0.5 text-[11px] gap-1"
      : "px-2 py-0.5 text-xs gap-1.5";

  return (
    <span
      className={`inline-flex items-center rounded-md border font-mono font-semibold tracking-tight ${sizeClasses} ${meta.classes} ${
        meta.pulse ? "animate-pulse" : ""
      }`}
    >
      {meta.pulse && (
        <span className="h-1.5 w-1.5 rounded-full bg-current" />
      )}
      <span>{meta.short}</span>
      {showLabel && (
        <span className="font-sans font-medium opacity-90">· {meta.label}</span>
      )}
    </span>
  );
}
