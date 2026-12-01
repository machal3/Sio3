import type { TestResult, VerdictStatus } from "./types";

/** Kolejność „ważności” werdyktów — grupa pokazuje najgorszy werdykt swoich testów. */
const SEVERITY: VerdictStatus[] = ["SE", "CE", "RE", "MLE", "TLE", "WA", "RUNNING", "QUEUED", "PENDING", "OK"];

export interface GroupResult {
  number: number;
  tests: TestResult[];
  /** Wynik grupy = minimum punktów testów (jak w backendzie, `scoring::total_score`). */
  points: number;
  maxPoints: number;
  status: VerdictStatus;
  maxTimeMs: number | null;
}

export function groupTestResults(tests: TestResult[]): GroupResult[] {
  const byGroup = new Map<number, TestResult[]>();
  for (const t of tests) {
    // Stare wyniki bez numeru grupy: każdy test jako osobna grupa.
    const key = t.group_number ?? -t.ordinal;
    byGroup.set(key, [...(byGroup.get(key) ?? []), t]);
  }
  return [...byGroup.entries()]
    .sort(([a], [b]) => (a < 0 && b < 0 ? b - a : a - b))
    .map(([number, items]) => {
      const times = items
        .map((t) => t.time_ms ?? t.execution_time_ms)
        .filter((t): t is number => t !== null && t !== undefined);
      return {
        number: number < 0 ? -number : number,
        tests: items,
        points: Math.min(...items.map((t) => t.points)),
        maxPoints: items[0].max_points,
        status: items
          .map((t) => t.status)
          .reduce((worst, s) =>
            SEVERITY.indexOf(s) < SEVERITY.indexOf(worst) ? s : worst
          ),
        maxTimeMs: times.length ? Math.max(...times) : null,
      };
    });
}

/** Równy podział `total` między grupy punktowane (numer > 0); reszta do ostatnich, jak `split_points` w backendzie. */
export function splitEvenly(total: number, numbers: number[]): number[] {
  const scored = numbers.filter((n) => n > 0);
  const targets = scored.length ? scored : numbers;
  const base = Math.floor(total / Math.max(1, targets.length));
  const rest = total - base * targets.length;
  return numbers.map((n) => {
    const idx = targets.indexOf(n);
    if (idx < 0) return 0;
    return base + (idx >= targets.length - rest ? 1 : 0);
  });
}

/** Skaluje punkty proporcjonalnie do nowej sumy (metoda największych reszt — suma zawsze się zgadza). */
export function rescale(points: number[], numbers: number[], total: number): number[] {
  const sum = points.reduce((a, b) => a + b, 0);
  if (sum === 0) return splitEvenly(total, numbers);
  const exact = points.map((p) => (p * total) / sum);
  const result = exact.map(Math.floor);
  let missing = total - result.reduce((a, b) => a + b, 0);
  const order = exact
    .map((e, i) => [e - Math.floor(e), i] as const)
    .sort((a, b) => b[0] - a[0]);
  for (const [, i] of order) {
    if (missing <= 0) break;
    result[i] += 1;
    missing -= 1;
  }
  return result;
}

export function groupLabel(number: number, name?: string): string {
  if (name) return name;
  return number === 0 ? "Przykłady" : `Grupa ${number}`;
}
