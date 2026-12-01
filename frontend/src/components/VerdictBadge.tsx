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
  dotColor: string;
  pulse?: boolean;
}

export function getVerdictMeta(status: VerdictStatus): VerdictMeta {
  switch (status) {
    case "OK":
      return {
        short: "OK",
        label: "Zaakceptowano",
        classes:
          "border-emerald-700/25 bg-emerald-600/10 text-emerald-800 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-300",
        dotColor: "bg-emerald-600 dark:bg-emerald-400",
      };
    case "WA":
      return {
        short: "WA",
        label: "Błędna odpowiedź",
        classes:
          "border-red-700/25 bg-red-600/10 text-red-800 dark:border-red-400/25 dark:bg-red-400/10 dark:text-red-300",
        dotColor: "bg-red-600 dark:bg-red-400",
      };
    case "TLE":
      return {
        short: "TLE",
        label: "Przekroczono limit czasu",
        classes:
          "border-amber-700/30 bg-amber-500/12 text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/10 dark:text-amber-300",
        dotColor: "bg-amber-600 dark:bg-amber-400",
      };
    case "MLE":
      return {
        short: "MLE",
        label: "Przekroczono limit pamięci",
        classes:
          "border-amber-700/30 bg-amber-500/12 text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/10 dark:text-amber-300",
        dotColor: "bg-amber-600 dark:bg-amber-400",
      };
    case "CE":
      return {
        short: "CE",
        label: "Błąd kompilacji",
        classes:
          "border-stone-500/30 bg-stone-500/12 text-stone-800 dark:border-stone-400/25 dark:bg-stone-400/12 dark:text-stone-300",
        dotColor: "bg-stone-600 dark:bg-stone-400",
      };
    case "RE":
      return {
        short: "RE",
        label: "Błąd wykonania",
        classes:
          "border-orange-700/25 bg-orange-600/10 text-orange-900 dark:border-orange-400/25 dark:bg-orange-400/10 dark:text-orange-300",
        dotColor: "bg-orange-600 dark:bg-orange-400",
      };
    case "PENDING":
    case "QUEUED":
      return {
        short: "KOLEJKA",
        label: "W kolejce",
        classes: "border-line-strong bg-subtle text-ink-soft",
        dotColor: "bg-ink-muted",
        pulse: true,
      };
    case "RUNNING":
      return {
        short: "TESTY",
        label: "Sprawdzanie",
        classes: "border-accent/30 bg-accent-soft text-accent",
        dotColor: "bg-current",
        pulse: true,
      };
    case "SE":
      return {
        short: "SE",
        label: "Błąd systemu",
        classes: "border-line-strong bg-subtle text-ink-soft",
        dotColor: "bg-ink-muted",
      };
    default:
      return {
        short: status,
        label: status,
        classes: "border-line bg-subtle text-ink-soft",
        dotColor: "bg-ink-muted",
      };
  }
}

export function formatHeadlineVerdict(
  status: VerdictStatus,
  tests: TestResult[]
): string {
  const meta = getVerdictMeta(status);
  if (status === "OK") {
    return "Zaakceptowano";
  }
  if (status === "CE") {
    return "Błąd kompilacji";
  }
  if (status === "PENDING" || status === "QUEUED") {
    return "Oczekuje w kolejce…";
  }
  if (status === "RUNNING") {
    return "Wykonywanie testów…";
  }

  const firstFailed = tests.find((t) => t.status !== "OK");
  if (firstFailed) {
    return `${meta.label} · test #${firstFailed.ordinal}`;
  }
  return meta.label;
}

export function VerdictBadge({
  status,
  size = "md",
  showLabel = false,
}: VerdictBadgeProps) {
  const meta = getVerdictMeta(status);

  const sizeClasses =
    size === "lg"
      ? "px-2.5 py-1 text-xs gap-1.5"
      : size === "sm"
      ? "px-1.5 py-0.5 text-[11px] gap-1"
      : "px-2 py-0.5 text-[11px] gap-1.5";

  return (
    <span
      className={`inline-flex items-center rounded border font-mono font-semibold leading-none tracking-tight ${sizeClasses} ${meta.classes}`}
    >
      <span
        className={`h-1.5 w-1.5 rounded-full ${meta.dotColor} ${
          meta.pulse ? "animate-pulse" : ""
        }`}
      />
      <span>{meta.short}</span>
      {showLabel && (
        <span className="font-sans font-normal opacity-85">· {meta.label}</span>
      )}
    </span>
  );
}
