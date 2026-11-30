import { useCallback, useEffect, useState } from "react";
import { useLocation } from "react-router-dom";
import { fetchSubmissionDetail, submitSolution } from "../api";
import { CodeWorkspace } from "../components/CodeWorkspace";
import {
  DEFAULT_CPP_TEMPLATE,
  loadCodeDraft,
  recordSubmissionCreated,
  recordSubmissionEvaluated,
  saveCodeDraft,
  type ThemeMode,
} from "../storage";
import type { ProblemDetail, SubmissionDetail } from "../types";

interface ProblemWorkspacePageProps {
  theme: ThemeMode;
  problem: ProblemDetail;
  groupId?: number;
}

interface LocationState {
  restoredFromSubmissionId?: number;
}

export function ProblemWorkspacePage({ theme, problem, groupId }: ProblemWorkspacePageProps) {
  const location = useLocation();
  const [error, setError] = useState<string | null>(null);
  const [code, setCode] = useState(() => loadCodeDraft(problem.id) ?? (problem.starter_code || DEFAULT_CPP_TEMPLATE));
  const [restoredNotice, setRestoredNotice] = useState<string | null>(null);

  const [isSubmitting, setIsSubmitting] = useState(false);
  const [activeSubmissionId, setActiveSubmissionId] = useState<number | null>(null);
  const [activeSubmission, setActiveSubmission] = useState<SubmissionDetail | null>(null);
  const [loadingSubmission, setLoadingSubmission] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);

  useEffect(() => {
    const locState = location.state as LocationState | null;
    if (locState?.restoredFromSubmissionId) {
      setRestoredNotice(`Wklejono kod ze zgłoszenia #${locState.restoredFromSubmissionId}`);
      const t = window.setTimeout(() => setRestoredNotice(null), 4000);
      return () => window.clearTimeout(t);
    }
    setRestoredNotice(null);
  }, [location.state]);

  const handleCodeChange = useCallback((next: string) => {
    setCode(next);
    saveCodeDraft(problem.id, next);
  }, [problem.id]);

  const handleReset = useCallback(() => {
    const template = problem.starter_code || DEFAULT_CPP_TEMPLATE;
    setCode(template);
    saveCodeDraft(problem.id, template);
    setRestoredNotice(null);
  }, [problem]);

  const handleSubmit = useCallback(async () => {
    if (isSubmitting || !code.trim()) return;
    setIsSubmitting(true);
    setError(null);
    setDrawerOpen(true);
    setLoadingSubmission(true);
    setActiveSubmission(null);
    setActiveSubmissionId(null);

    try {
      const created = await submitSolution(problem.id, code, groupId);
      recordSubmissionCreated(problem.id, created.id);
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
  }, [problem, isSubmitting, code, groupId]);

  // Globalny skrót Ctrl+Enter, gdy fokus jest poza edytorem.
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
        // Jeśli fokus jest wewnątrz CodeMirror, jego własna mapa klawiszy już obsługuje zdarzenie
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

  // Polling wyniku wysłanego zgłoszenia co 800 ms dopóki trwa sprawdzanie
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
          recordSubmissionEvaluated(detail.problem_id, detail.id, detail.status);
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
    <>
      {error && (
        <div className="mx-3 my-2 rounded-lg border border-red-500/40 bg-red-500/10 px-3.5 py-2 text-xs text-red-700 dark:text-red-300 flex items-center justify-between">
          <span>{error}</span>
          <button
            type="button"
            onClick={() => setError(null)}
            className="font-medium underline cursor-pointer"
          >
            Zamknij
          </button>
        </div>
      )}

      <div className="flex min-h-[520px] flex-1 flex-col overflow-hidden rounded-xl border border-zinc-200 dark:border-zinc-800">
        <CodeWorkspace
          code={code}
          evalMode={problem.eval_mode}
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
    </>
  );
}
