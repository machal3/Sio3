export interface ScoreBadgeMeta {
  label: string;
  title: string;
  classes: string;
}

export function scoreBadgeMeta(
  score: number | null | undefined,
  maxPoints: number | null | undefined,
  options?: { titlePrefix?: string; showMax?: boolean }
): ScoreBadgeMeta {
  const prefix = options?.titlePrefix ?? "Wynik";

  if (score === null || score === undefined) {
    return {
      label: "—",
      title: "Brak ocenionych zgłoszeń",
      classes: "border-line bg-code-bg text-ink-muted",
    };
  }

  const max = maxPoints ?? 0;
  const ratio = max > 0 ? (score / max) * 100 : score > 0 ? 100 : 0;
  const title =
    max > 0
      ? `${prefix}: ${score} / ${max} pkt (${Math.round(ratio)}%)`
      : `${prefix}: ${score} pkt`;
  const label =
    options?.showMax && max > 0 ? `${score}/${max}` : String(score);

  if (ratio >= 90) {
    return {
      label,
      title,
      classes:
        "border-emerald-700/35 bg-emerald-600/16 text-emerald-800 dark:border-emerald-400/35 dark:bg-emerald-400/16 dark:text-emerald-300",
    };
  }
  if (ratio >= 75) {
    return {
      label,
      title,
      classes:
        "border-lime-700/30 bg-lime-500/14 text-lime-800 dark:border-lime-400/30 dark:bg-lime-400/14 dark:text-lime-300",
    };
  }
  if (ratio > 10) {
    return {
      label,
      title,
      classes:
        "border-amber-700/30 bg-amber-500/14 text-amber-900 dark:border-amber-400/30 dark:bg-amber-400/12 dark:text-amber-300",
    };
  }
  return {
    label,
    title,
    classes:
      "border-red-700/30 bg-red-600/12 text-red-800 dark:border-red-400/30 dark:bg-red-400/12 dark:text-red-300",
  };
}
