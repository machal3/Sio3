import { useCallback, useEffect, useState } from "react";
import {
  fetchHealth,
  fetchProblemDetail,
  fetchProblems,
  fetchSubmissionDetail,
  fetchSubmissions,
  submitSolution,
} from "./api";
import { CodeEditor } from "./components/CodeEditor";
import { SubmissionReport } from "./components/SubmissionReport";
import { VerdictBadge } from "./components/VerdictBadge";
import type {
  HealthResponse,
  ProblemDetail,
  ProblemSummary,
  SubmissionDetail,
  SubmissionSummary,
} from "./types";

function draftKey(problemId: number): string {
  return `pw_judge_draft_v4_${problemId}`;
}

export function App() {
  const [health, setHealth] = useState<HealthResponse | null>(null);
  const [problems, setProblems] = useState<ProblemSummary[]>([]);
  const [selectedProblemId, setSelectedProblemId] = useState<number | null>(null);
  const [problemDetail, setProblemDetail] = useState<ProblemDetail | null>(null);

  const [code, setCode] = useState<string>("");
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [errorBanner, setErrorBanner] = useState<string | null>(null);

  const [recentSubmissions, setRecentSubmissions] = useState<SubmissionSummary[]>([]);
  const [selectedSubmissionId, setSelectedSubmissionId] = useState<number | null>(null);
  const [submissionDetail, setSubmissionDetail] = useState<SubmissionDetail | null>(null);
  const [loadingSubmission, setLoadingSubmission] = useState(false);
  const [copiedSampleId, setCopiedSampleId] = useState<number | null>(null);

  useEffect(() => {
    const ctrl = new AbortController();
    fetchHealth(ctrl.signal).then(setHealth).catch(() => null);
    fetchProblems(ctrl.signal)
      .then((list) => {
        setProblems(list);
        if (list.length > 0) {
          setSelectedProblemId((prev) => prev ?? list[0].id);
        }
      })
      .catch((err: unknown) => {
        if (err instanceof Error && err.name !== "AbortError") {
          setErrorBanner(err.message);
        }
      });

    const healthTimer = window.setInterval(() => {
      fetchHealth().then(setHealth).catch(() => null);
    }, 15000);

    return () => {
      ctrl.abort();
      window.clearInterval(healthTimer);
    };
  }, []);

  const refreshRecentSubmissions = useCallback(async (problemId: number) => {
    try {
      const items = await fetchSubmissions(problemId, 12);
      setRecentSubmissions(items);
    } catch {
      // Ignorujemy chwilowy błąd odświeżenia listy
    }
  }, []);

  useEffect(() => {
    if (selectedProblemId === null) return;
    const ctrl = new AbortController();
    setErrorBanner(null);

    fetchProblemDetail(selectedProblemId, ctrl.signal)
      .then((detail) => {
        setProblemDetail(detail);
        const saved = localStorage.getItem(draftKey(detail.id));
        setCode(saved ?? detail.starter_code);
      })
      .catch((err: unknown) => {
        if (err instanceof Error && err.name !== "AbortError") {
          setErrorBanner(err.message);
        }
      });

    fetchSubmissions(selectedProblemId, 12, ctrl.signal)
      .then((items) => {
        setRecentSubmissions(items);
        if (items.length > 0) {
          setSelectedSubmissionId(items[0].id);
        } else {
          setSelectedSubmissionId(null);
          setSubmissionDetail(null);
        }
      })
      .catch(() => null);

    return () => ctrl.abort();
  }, [selectedProblemId]);

  useEffect(() => {
    if (selectedSubmissionId === null) {
      setSubmissionDetail(null);
      return;
    }

    let cancelled = false;
    let timerId: number | undefined;

    const loadOnce = async (initial: boolean) => {
      if (initial) setLoadingSubmission(true);
      try {
        const detail = await fetchSubmissionDetail(selectedSubmissionId);
        if (cancelled) return;
        setSubmissionDetail(detail);
        setLoadingSubmission(false);

        if (detail.status === "PENDING" || detail.status === "RUNNING") {
          timerId = window.setTimeout(() => loadOnce(false), 400);
        } else if (selectedProblemId !== null) {
          void refreshRecentSubmissions(selectedProblemId);
        }
      } catch (err: unknown) {
        if (!cancelled) {
          setLoadingSubmission(false);
          if (err instanceof Error) setErrorBanner(err.message);
        }
      }
    };

    void loadOnce(true);

    return () => {
      cancelled = true;
      if (timerId !== undefined) window.clearTimeout(timerId);
    };
  }, [selectedSubmissionId, selectedProblemId, refreshRecentSubmissions]);

  const handleCodeChange = (nextCode: string) => {
    setCode(nextCode);
    if (selectedProblemId !== null) {
      localStorage.setItem(draftKey(selectedProblemId), nextCode);
    }
  };

  const handleResetTemplate = () => {
    if (!problemDetail) return;
    setCode(problemDetail.starter_code);
    localStorage.setItem(draftKey(problemDetail.id), problemDetail.starter_code);
  };

  const handleSubmit = async () => {
    if (selectedProblemId === null || isSubmitting) return;
    setIsSubmitting(true);
    setErrorBanner(null);
    try {
      const created = await submitSolution(selectedProblemId, code);
      setSelectedSubmissionId(created.id);
      await refreshRecentSubmissions(selectedProblemId);
    } catch (err: unknown) {
      setErrorBanner(
        err instanceof Error ? err.message : "Nie udało się wysłać zgłoszenia"
      );
    } finally {
      setIsSubmitting(false);
    }
  };

  const copySample = async (tcId: number, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedSampleId(tcId);
      window.setTimeout(() => setCopiedSampleId(null), 1500);
    } catch {
      // Clipboard API niedostępne np. bez HTTPS
    }
  };

  const samples =
    problemDetail?.test_cases.filter(
      (tc) => tc.is_sample && tc.sample_input !== undefined
    ) ?? [];

  return (
    <div className="min-h-screen flex flex-col bg-slate-950 text-slate-100">
      <header className="border-b border-slate-800/90 bg-slate-900/80 backdrop-blur">
        <div className="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-4 px-4 py-3 sm:px-6">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-lg bg-sky-600 font-mono text-sm font-bold text-white shadow">
              PW
            </div>
            <div>
              <div className="flex items-center gap-2">
                <span className="text-base font-bold tracking-tight text-white">
                  pw-judge
                </span>
                <span className="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-[11px] text-sky-300 border border-slate-700">
                  {health?.stage ?? "v0.4"}
                </span>
              </div>
              <p className="text-xs text-slate-400">
                Wydział MiNI · Politechnika Warszawska
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2 text-xs">
            <span
              className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 font-medium ${
                health?.status === "ok"
                  ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300"
                  : health
                  ? "border-amber-500/30 bg-amber-500/10 text-amber-300"
                  : "border-slate-700 bg-slate-800 text-slate-400"
              }`}
            >
              <span
                className={`h-2 w-2 rounded-full ${
                  health?.status === "ok"
                    ? "bg-emerald-400"
                    : health
                    ? "bg-amber-400"
                    : "bg-slate-500"
                }`}
              />
              {health?.status === "ok"
                ? "Sandbox & Kolejka aktywne"
                : health
                ? `Tryb awaryjny (DB: ${health.checks.postgres}, Redis: ${health.checks.redis})`
                : "Łączenie z API..."}
            </span>
          </div>
        </div>
      </header>

      <main className="mx-auto w-full max-w-7xl flex-1 px-4 py-6 sm:px-6">
        {errorBanner && (
          <div className="mb-5 rounded-xl border border-rose-500/40 bg-rose-500/10 px-4 py-3 text-sm text-rose-200 flex items-center justify-between">
            <span>{errorBanner}</span>
            <button
              type="button"
              onClick={() => setErrorBanner(null)}
              className="text-xs text-rose-300 hover:text-white cursor-pointer"
            >
              Zamknij
            </button>
          </div>
        )}

        <section className="mb-6">
          <div className="mb-2 text-xs font-semibold uppercase tracking-wider text-slate-400">
            Lista zadań
          </div>
          <div className="grid grid-cols-1 sm:grid-cols-2 lg:grid-cols-4 gap-3">
            {problems.map((p) => {
              const active = p.id === selectedProblemId;
              const isC = p.eval_mode === "c_unit";
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => setSelectedProblemId(p.id)}
                  className={`text-left rounded-xl border p-3.5 transition-all cursor-pointer ${
                    active
                      ? "border-sky-500 bg-sky-500/10 shadow-md shadow-sky-950/40"
                      : "border-slate-800 bg-slate-900/60 hover:border-slate-700 hover:bg-slate-900"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-mono text-xs text-sky-400">
                      #{p.id}
                    </span>
                    <div className="flex items-center gap-1.5">
                      <span
                        className={`rounded px-1.5 py-0.5 font-mono text-[10px] border ${
                          isC
                            ? "bg-teal-500/15 text-teal-300 border-teal-500/30"
                            : "bg-slate-800 text-slate-300 border-slate-700"
                        }`}
                      >
                        {isC ? "C17+ASan" : "C++20"}
                      </span>
                      {p.has_custom_checker && (
                        <span className="rounded bg-indigo-500/15 px-1.5 py-0.5 font-mono text-[10px] text-indigo-300 border border-indigo-500/30">
                          testlib
                        </span>
                      )}
                    </div>
                  </div>
                  <div className="mt-1.5 text-sm font-semibold text-slate-100 line-clamp-2">
                    {p.title}
                  </div>
                  <div className="mt-2 flex items-center gap-2 text-xs text-slate-400 font-mono">
                    <span>{(p.time_limit_ms / 1000).toFixed(2)} s</span>
                    <span>·</span>
                    <span>{(p.memory_limit_kb / 1024).toFixed(0)} MiB</span>
                    <span>·</span>
                    <span>{p.test_count} testy</span>
                  </div>
                </button>
              );
            })}
          </div>
        </section>

        <div className="grid grid-cols-1 lg:grid-cols-12 gap-6 items-start">
          <div className="lg:col-span-5 flex flex-col gap-6">
            {problemDetail && (
              <section className="rounded-xl border border-slate-800 bg-slate-900/80 p-5 shadow-lg">
                <div className="flex flex-wrap items-start justify-between gap-2 border-b border-slate-800 pb-3">
                  <div>
                    <span className="font-mono text-xs text-sky-400">
                      Zadanie #{problemDetail.id} · {problemDetail.slug}
                    </span>
                    <h1 className="text-lg font-bold text-white mt-0.5">
                      {problemDetail.title}
                    </h1>
                  </div>
                  <div className="flex flex-wrap gap-2 font-mono text-xs">
                    <span className="rounded-md border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-slate-200">
                      Limit czasu: {problemDetail.time_limit_ms} ms
                    </span>
                    <span className="rounded-md border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-slate-200">
                      Pamięć: {(problemDetail.memory_limit_kb / 1024).toFixed(0)} MiB
                    </span>
                  </div>
                </div>

                <div className="mt-4 text-sm leading-relaxed text-slate-200 whitespace-pre-line">
                  {problemDetail.statement}
                </div>

                {samples.length > 0 && (
                  <div className="mt-5 space-y-4">
                    {samples.map((s) => (
                      <div
                        key={s.id}
                        className="grid grid-cols-1 sm:grid-cols-2 gap-3"
                      >
                        <div>
                          <div className="mb-1 flex items-center justify-between text-xs text-slate-400">
                            <span className="font-semibold">Wejście ({s.name})</span>
                            {s.sample_input !== undefined && (
                              <button
                                type="button"
                                onClick={() => copySample(s.id, s.sample_input ?? "")}
                                className="text-[11px] text-sky-400 hover:text-sky-300 cursor-pointer"
                              >
                                {copiedSampleId === s.id ? "Skopiowano!" : "Kopiuj"}
                              </button>
                            )}
                          </div>
                          <pre className="rounded-lg border border-slate-800 bg-slate-950 p-2.5 text-xs text-slate-200 overflow-x-auto">
                            {s.sample_input?.trimEnd() ?? ""}
                          </pre>
                        </div>
                        <div>
                          <div className="mb-1 text-xs font-semibold text-slate-400">
                            {problemDetail.has_custom_checker
                              ? "Przykładowe wyjście"
                              : "Wyjście wzorcowe"}
                          </div>
                          <pre className="rounded-lg border border-slate-800 bg-slate-950 p-2.5 text-xs text-emerald-300 overflow-x-auto">
                            {s.sample_output?.trimEnd() ?? ""}
                          </pre>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
              </section>
            )}

            <section className="rounded-xl border border-slate-800 bg-slate-900/80 shadow-lg overflow-hidden">
              <div className="flex items-center justify-between border-b border-slate-800 bg-slate-900 px-4 py-3">
                <h2 className="text-sm font-semibold text-slate-200">
                  Ostatnie zgłoszenia (Zadanie #{selectedProblemId ?? "—"})
                </h2>
                {selectedProblemId !== null && (
                  <button
                    type="button"
                    onClick={() => void refreshRecentSubmissions(selectedProblemId)}
                    className="text-xs text-slate-400 hover:text-sky-300 cursor-pointer"
                  >
                    Odśwież
                  </button>
                )}
              </div>

              {recentSubmissions.length === 0 ? (
                <div className="p-5 text-center text-xs text-slate-500">
                  Brak zgłoszeń dla tego zadania — wyślij pierwsze rozwiązanie!
                </div>
              ) : (
                <div className="overflow-x-auto">
                  <table className="w-full text-left text-xs">
                    <thead className="border-b border-slate-800 bg-slate-950/60 text-slate-400">
                      <tr>
                        <th className="px-3.5 py-2">ID</th>
                        <th className="px-3.5 py-2">Status</th>
                        <th className="px-3.5 py-2 text-right">Czas</th>
                        <th className="px-3.5 py-2 text-right">Pamięć</th>
                      </tr>
                    </thead>
                    <tbody className="divide-y divide-slate-800/60">
                      {recentSubmissions.map((sub) => {
                        const selected = sub.id === selectedSubmissionId;
                        return (
                          <tr
                            key={sub.id}
                            onClick={() => setSelectedSubmissionId(sub.id)}
                            className={`cursor-pointer transition-colors ${
                              selected
                                ? "bg-sky-500/15"
                                : "hover:bg-slate-800/40"
                            }`}
                          >
                            <td className="px-3.5 py-2.5 font-mono text-sky-400 font-medium">
                              #{sub.id}
                            </td>
                            <td className="px-3.5 py-2.5">
                              <VerdictBadge status={sub.status} />
                            </td>
                            <td className="px-3.5 py-2.5 text-right font-mono text-slate-300">
                              {sub.execution_time_ms !== null
                                ? `${sub.execution_time_ms} ms`
                                : "—"}
                            </td>
                            <td className="px-3.5 py-2.5 text-right font-mono text-slate-300">
                              {sub.memory_kb !== null
                                ? `${sub.memory_kb} KB`
                                : "—"}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          </div>

          <div className="lg:col-span-7 flex flex-col gap-6">
            <CodeEditor
              code={code}
              evalMode={problemDetail?.eval_mode ?? "cpp_io"}
              hasCustomChecker={problemDetail?.has_custom_checker ?? false}
              onChange={handleCodeChange}
              onSubmit={() => void handleSubmit()}
              isSubmitting={isSubmitting}
              onResetTemplate={handleResetTemplate}
            />

            <SubmissionReport
              submission={submissionDetail}
              loading={loadingSubmission}
            />
          </div>
        </div>
      </main>
    </div>
  );
}
