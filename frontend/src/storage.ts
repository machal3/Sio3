import type { VerdictStatus } from "./types";

export type ThemeMode = "light" | "dark";
export type LocalProblemState = "solved" | "attempted";

interface ProblemProgressEntry {
  state: LocalProblemState;
  submissionIds: number[];
  lastSubmissionId?: number;
  updatedAt: string;
}

export type ProgressMap = Record<string, ProblemProgressEntry>;

const THEME_KEY = "pw_judge_theme";
const PROGRESS_PREFIX = "pw_judge_user_progress_v1";
const DRAFT_PREFIX = "pw_judge_code_draft_";

/**
 * Szkice kodu i postępy są przypisane do konta (komputery w laboratoriach są współdzielone):
 * klucze mają przestrzeń `u<id>` albo `anon`. Po zalogowaniu dane anonimowe przechodzą na konto,
 * po wylogowaniu dane konta są usuwane z przeglądarki.
 */
let storageScope = "anon";

function progressKey(scope = storageScope): string {
  return `${PROGRESS_PREFIX}_${scope}`;
}

function scopedKeys(scope: string): string[] {
  const keys: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key?.startsWith(`${DRAFT_PREFIX}${scope}_`) || key === progressKey(scope)) {
      keys.push(key);
    }
  }
  return keys;
}

/** Dane sprzed wprowadzenia kont (bez przestrzeni) traktujemy jak anonimowe. */
function migrateLegacyKeys(): void {
  const legacy: string[] = [];
  for (let i = 0; i < localStorage.length; i++) {
    const key = localStorage.key(i);
    if (key && /^pw_judge_code_draft_\d+$/.test(key)) legacy.push(key);
  }
  for (const key of legacy) {
    const target = `${DRAFT_PREFIX}anon_${key.slice(DRAFT_PREFIX.length)}`;
    if (localStorage.getItem(target) === null) {
      localStorage.setItem(target, localStorage.getItem(key) ?? "");
    }
    localStorage.removeItem(key);
  }
  const oldProgress = localStorage.getItem(PROGRESS_PREFIX);
  if (oldProgress !== null) {
    if (localStorage.getItem(progressKey("anon")) === null) {
      localStorage.setItem(progressKey("anon"), oldProgress);
    }
    localStorage.removeItem(PROGRESS_PREFIX);
  }
}

try {
  migrateLegacyKeys();
} catch {
  // Brak dostępu do localStorage
}

export function setStorageUser(userId: number | null): void {
  const next = userId === null ? "anon" : `u${userId}`;
  try {
    migrateLegacyKeys();
    if (next !== "anon") {
      for (const key of scopedKeys("anon")) {
        const target = key.replace(/_anon(_|$)/, `_${next}$1`);
        if (localStorage.getItem(target) === null) {
          localStorage.setItem(target, localStorage.getItem(key) ?? "");
        }
        localStorage.removeItem(key);
      }
    }
  } catch {
    // Brak dostępu do localStorage
  }
  storageScope = next;
}

export function clearUserStorage(userId: number): void {
  try {
    for (const key of scopedKeys(`u${userId}`)) localStorage.removeItem(key);
  } catch {
    // Brak dostępu do localStorage
  }
}
const LAST_PROBLEM_PREFIX = "pw_judge_last_problem_";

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
    // Brak dostępu do localStorage
  }
}

function draftKey(problemId: number, language?: string): string {
  return language
    ? `${DRAFT_PREFIX}${storageScope}_${problemId}_${language}`
    : `${DRAFT_PREFIX}${storageScope}_${problemId}`;
}

export function loadCodeDraft(
  problemId: number,
  language?: string
): string | null {
  try {
    if (language) {
      const langDraft = localStorage.getItem(draftKey(problemId, language));
      if (langDraft !== null) return langDraft;
      if (language === "cpp20" || language === "c17") {
        return localStorage.getItem(draftKey(problemId));
      }
      return null;
    }
    return localStorage.getItem(draftKey(problemId));
  } catch {
    return null;
  }
}

export function saveCodeDraft(
  problemId: number,
  code: string,
  language?: string
): void {
  try {
    localStorage.setItem(draftKey(problemId, language), code);
  } catch {
    // Przepełnienie localStorage
  }
}

export function loadLastLanguage(problemId: number): string | null {
  try {
    return localStorage.getItem(
      `${DRAFT_PREFIX}${storageScope}_lang_${problemId}`
    );
  } catch {
    return null;
  }
}

export function saveLastLanguage(problemId: number, language: string): void {
  try {
    localStorage.setItem(
      `${DRAFT_PREFIX}${storageScope}_lang_${problemId}`,
      language
    );
  } catch {
    // Ignorujemy
  }
}

export function getLastProblemId(groupSlug?: string | null): number | undefined {
  try {
    const raw = sessionStorage.getItem(`${LAST_PROBLEM_PREFIX}${groupSlug ?? "_global"}`);
    if (!raw) return undefined;
    const num = Number(raw);
    return Number.isSafeInteger(num) && num > 0 ? num : undefined;
  } catch {
    return undefined;
  }
}

export function setLastProblemId(problemId: number, groupSlug?: string | null): void {
  try {
    sessionStorage.setItem(`${LAST_PROBLEM_PREFIX}${groupSlug ?? "_global"}`, String(problemId));
  } catch {
    // Ignorujemy brak sessionStorage
  }
}

export function readProgressMap(): ProgressMap {
  try {
    const raw = localStorage.getItem(progressKey());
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
    localStorage.setItem(progressKey(), JSON.stringify(map));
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

export function formatTimeLimit(ms: number): string {
  if (ms < 1000) return `${ms} ms`;
  const sec = ms / 1000;
  if (ms % 1000 === 0) return `${sec} s`;
  if (ms % 100 === 0) return `${sec.toFixed(1)} s`;
  return `${sec.toFixed(2)} s`;
}

export function formatMemoryMb(kb: number | null | undefined): string {
  if (kb === null || kb === undefined) return "—";
  const mb = kb / 1024;
  return mb >= 10 ? `${mb.toFixed(1)} MB` : `${mb.toFixed(2)} MB`;
}

export function formatMemoryDetailed(kb: number | null | undefined): string {
  if (kb === null || kb === undefined) return "—";
  return `${(kb / 1024).toFixed(2)} MB`;
}

const shortTimeFmt = new Intl.DateTimeFormat("pl-PL", {
  hour: "2-digit",
  minute: "2-digit",
});

const shortDayMonthFmt = new Intl.DateTimeFormat("pl-PL", {
  day: "numeric",
  month: "short",
});

const shortDayMonthYearFmt = new Intl.DateTimeFormat("pl-PL", {
  day: "numeric",
  month: "short",
  year: "numeric",
});

export function formatCompactTimestamp(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;

  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();

  const yesterday = new Date(now);
  yesterday.setDate(now.getDate() - 1);
  const isYesterday =
    date.getFullYear() === yesterday.getFullYear() &&
    date.getMonth() === yesterday.getMonth() &&
    date.getDate() === yesterday.getDate();

  const time = shortTimeFmt.format(date);
  if (sameDay) return `dziś, ${time}`;
  if (isYesterday) return `wczoraj, ${time}`;
  if (date.getFullYear() === now.getFullYear()) {
    return `${shortDayMonthFmt.format(date)}, ${time}`;
  }
  return `${shortDayMonthYearFmt.format(date)}, ${time}`;
}
