import type { VerdictStatus } from "./types";

export type ThemeMode = "light" | "dark";
export type LocalProblemState = "solved" | "attempted";

interface ProblemProgressEntry {
  state: LocalProblemState;
  submissionIds: number[];
  lastSubmissionId?: number;
  updatedAt: string;
}

type ProgressMap = Record<string, ProblemProgressEntry>;

const THEME_KEY = "pw_judge_theme";
const PROGRESS_KEY = "pw_judge_user_progress_v1";

export const DEFAULT_CPP_TEMPLATE = `#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    return 0;
}
`;

export function getInitialTheme(): ThemeMode {
  try {
    const saved = localStorage.getItem(THEME_KEY);
    if (saved === "light" || saved === "dark") {
      return saved;
    }
    return window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  } catch {
    return "dark";
  }
}

export function applyAndSaveTheme(theme: ThemeMode): void {
  document.documentElement.classList.toggle("dark", theme === "dark");
  try {
    localStorage.setItem(THEME_KEY, theme);
  } catch {
    // Brak dostępu do localStorage w trybie prywatnym
  }
}

function draftKey(problemId: number): string {
  return `pw_judge_code_draft_${problemId}`;
}

export function loadCodeDraft(problemId: number): string | null {
  try {
    return localStorage.getItem(draftKey(problemId));
  } catch {
    return null;
  }
}

export function saveCodeDraft(problemId: number, code: string): void {
  try {
    localStorage.setItem(draftKey(problemId), code);
  } catch {
    // Ignorujemy przepełnienie localStorage
  }
}

export function readProgressMap(): ProgressMap {
  try {
    const raw = localStorage.getItem(PROGRESS_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (parsed && typeof parsed === "object") {
      return parsed as ProgressMap;
    }
    return {};
  } catch {
    return {};
  }
}

function writeProgressMap(map: ProgressMap): void {
  try {
    localStorage.setItem(PROGRESS_KEY, JSON.stringify(map));
  } catch {
    // Ignorujemy błędy zapisu
  }
}

export function recordSubmissionCreated(problemId: number, submissionId: number): void {
  const map = readProgressMap();
  const key = String(problemId);
  const prev = map[key];
  const ids = prev ? Array.from(new Set([...prev.submissionIds, submissionId])) : [submissionId];

  map[key] = {
    state: prev?.state === "solved" ? "solved" : "attempted",
    submissionIds: ids.slice(-100),
    lastSubmissionId: submissionId,
    updatedAt: new Date().toISOString(),
  };
  writeProgressMap(map);
}

export function recordSubmissionEvaluated(
  problemId: number,
  submissionId: number,
  verdict: VerdictStatus
): void {
  if (verdict === "PENDING" || verdict === "QUEUED" || verdict === "RUNNING") {
    return;
  }
  const map = readProgressMap();
  const key = String(problemId);
  const prev = map[key];

  // Aktualizujemy status lokalny, jeśli zgłoszenie pochodzi z tej przeglądarki lub użytkownik już próbował zadania
  const belongsToUser = prev?.submissionIds.includes(submissionId) ?? false;
  if (!belongsToUser) {
    return;
  }

  map[key] = {
    state: prev?.state === "solved" || verdict === "OK" ? "solved" : "attempted",
    submissionIds: prev?.submissionIds ?? [submissionId],
    lastSubmissionId: submissionId,
    updatedAt: new Date().toISOString(),
  };
  writeProgressMap(map);
}

export function formatMemoryMb(kb: number | null | undefined): string {
  if (kb === null || kb === undefined) return "—";
  const mb = kb / 1024;
  return mb >= 10 ? `${mb.toFixed(1)} MB` : `${mb.toFixed(2)} MB`;
}

export function formatMemoryDetailed(kb: number | null | undefined): string {
  if (kb === null || kb === undefined) return "—";
  return `${(kb / 1024).toFixed(2)} MB (${kb} KB)`;
}
