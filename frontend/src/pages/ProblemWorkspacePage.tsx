import { useCallback, useEffect, useMemo, useState } from "react";
import { useLocation } from "react-router-dom";
import { fetchSubmissionDetail, submitSolution } from "../api";
import { CodeWorkspace } from "../components/CodeWorkspace";
import {
  resolveEffectiveLanguages,
  starterCodeForLanguage,
} from "../languages";
import {
  loadCodeDraft,
  loadLastLanguage,
  recordSubmissionCreated,
  recordSubmissionEvaluated,
  saveCodeDraft,
  saveLastLanguage,
  type ThemeMode,
} from "../storage";
import type { LanguageId, ProblemDetail, SubmissionDetail } from "../types";

interface ProblemWorkspacePageProps {
  theme: ThemeMode;
  problem: ProblemDetail;
  groupId?: number;
  groupLanguages?: LanguageId[];
  onSubmissionCreated?: () => void;
}

interface LocationState {
  restoredFromSubmissionId?: number;
  restoredLanguage?: LanguageId;
}

export function ProblemWorkspacePage({
  theme,
  problem,
  groupId,
  groupLanguages,
  onSubmissionCreated,
}: ProblemWorkspacePageProps) {
  const location = useLocation();
  const allowedLanguages = useMemo(
    () =>
      resolveEffectiveLanguages(
        problem.eval_mode,
        problem.allowed_languages,
        groupLanguages
      ),
    [problem.eval_mode, problem.allowed_languages, groupLanguages]
  );

  const [language, setLanguage] = useState<LanguageId>(() => {
    const locState = location.state as LocationState | null;
    if (
      locState?.restoredLanguage &&
      allowedLanguages.includes(locState.restoredLanguage)
    ) {
      return locState.restoredLanguage;
    }
    const saved = loadLastLanguage(problem.id);
    if (saved && allowedLanguages.includes(saved)) {
      return saved;
    }
    return allowedLanguages[0];
  });

  const starterCode = useMemo(
    () =>
      starterCodeForLanguage(
        language,
        problem.eval_mode,
        problem.starter_code
      ),
    [language, problem.eval_mode, problem.starter_code]
  );

  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState(
    () => loadCodeDraft(problem.id, language) ?? starterCode
  );
  const [restoredNotice, setRestoredNotice] = useState<string | null>(null);

  const [isSubmitting, setIsSubmitting] = useState(false);
  const [activeSubmissionId, setActiveSubmissionId] = useState<number | null>(
    null
  );
  const [activeSubmission, setActiveSubmission] =
    useState<SubmissionDetail | null>(null);
  const [loadingSubmission, setLoadingSubmission] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);

  useEffect(() => {
    if (!allowedLanguages.includes(language)) {
      const fallback = allowedLanguages[0];
      setLanguage(fallback);
      const nextStarter = starterCodeForLanguage(
        fallback,
        problem.eval_mode,
        problem.starter_code
      );
      setCode(loadCodeDraft(problem.id, fallback) ?? nextStarter);
    }
  }, [
    allowedLanguages,
    language,
    problem.id,
    problem.eval_mode,
    problem.starter_code,
  ]);

  useEffect(() => {
    const locState = location.state as LocationState | null;
    if (locState?.restoredFromSubmissionId) {
      setRestoredNotice(`Ze zgłoszenia #${locState.restoredFromSubmissionId}`);
      const t = window.setTimeout(() => setRestoredNotice(null), 4000);
      return () => window.clearTimeout(t);
    }
    setRestoredNotice(null);
  }, [location.state]);

  const handleLanguageChange = useCallback(
    (nextLang: LanguageId) => {
      if (nextLang === language || !allowedLanguages.includes(nextLang)) return;
      setLanguage(nextLang);
      saveLastLanguage(problem.id, nextLang);
      const nextStarter = starterCodeForLanguage(
        nextLang,
        problem.eval_mode,
        problem.starter_code
      );
      setCode(loadCodeDraft(problem.id, nextLang) ?? nextStarter);
      setRestoredNotice(null);
    },
    [
      language,
      allowedLanguages,
      problem.id,
      problem.eval_mode,
      problem.starter_code,
    ]
  );

  const handleCodeChange = useCallback(
    (next: string) => {
      setCode(next);
      saveCodeDraft(problem.id, next, language);
    },
    [problem.id, language]
  );

  const handleReset = useCallback(() => {
    setCode(starterCode);
    saveCodeDraft(problem.id, starterCode, language);
    setRestoredNotice(null);
  }, [problem.id, starterCode, language]);

  const handleSubmit = useCallback(async () => {
    if (isSubmitting || !code.trim()) return;
    setIsSubmitting(true);
    setError(null);
    setDrawerOpen(true);
    setLoadingSubmission(true);
    setActiveSubmission(null);
    setActiveSubmissionId(null);

    try {
      const created = await submitSolution(
        problem.id,
        code,
        groupId,
        language
      );
      recordSubmissionCreated(problem.id, created.id);
      onSubmissionCreated?.();
      setActiveSubmissionId(created.id);
    } catch (err: unknown) {
      setLoadingSubmission(false);
      setDrawerOpen(false);
      setError(
        err instanceof Error ? err.message : "Nie udało się wysłać zgłoszenia."
      );
    } finally {
      setIsSubmitting(false);
    }
  }, [problem.id, isSubmitting, code, groupId, language, onSubmissionCreated]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        const target = e.target as HTMLElement | null;
        if (target?.closest(".cm-editor")) {
          return;
        }
        e.preventDefault();
        void handleSubmit();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleSubmit]);

  useEffect(() => {
    if (activeSubmissionId === null) return;

    let cancelled = false;
    let timerId: number | undefined;

    const pollOnce = async () => {
      try {
        const detail = await fetchSubmissionDetail(activeSubmissionId);
        if (cancelled) return;
        setActiveSubmission(detail);
        setLoadingSubmission(false);

        const inProgress =
          detail.status === "PENDING" ||
          detail.status === "QUEUED" ||
          detail.status === "RUNNING";

        if (inProgress) {
          timerId = window.setTimeout(pollOnce, 800);
        } else {
          recordSubmissionEvaluated(
            detail.problem_id,
            detail.id,
            detail.status
          );
        }
      } catch (err: unknown) {
        if (!cancelled) {
          setLoadingSubmission(false);
          if (err instanceof Error) {
            setError(err.message);
          }
        }
      }
    };

    void pollOnce();

    return () => {
      cancelled = true;
      if (timerId !== undefined) window.clearTimeout(timerId);
    };
  }, [activeSubmissionId]);

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {error && (
        <div
          role="alert"
          className="flex items-center justify-between gap-3 border-b border-red-700/30 bg-red-600/10 px-4 py-2.5 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          <span>{error}</span>
          <button
            type="button"
            onClick={() => setError(null)}
            className="cursor-pointer font-medium underline"
          >
            Zamknij
          </button>
        </div>
      )}

      <CodeWorkspace
        code={code}
        starterCode={starterCode}
        evalMode={problem.eval_mode}
        language={language}
        allowedLanguages={allowedLanguages}
        onLanguageChange={handleLanguageChange}
        timeLimitMs={problem.time_limit_ms}
        memoryLimitKb={problem.memory_limit_kb}
        theme={theme}
        isSubmitting={isSubmitting}
        restoredNotice={restoredNotice}
        onChange={handleCodeChange}
        onReset={handleReset}
        onSubmit={() => void handleSubmit()}
        drawerOpen={drawerOpen}
        onOpenDrawer={() => setDrawerOpen(true)}
        onCloseDrawer={() => setDrawerOpen(false)}
        activeSubmission={activeSubmission}
        loadingSubmission={loadingSubmission}
      />
    </div>
  );
}
