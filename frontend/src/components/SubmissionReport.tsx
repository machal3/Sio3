import type { SubmissionDetail } from "../types";
import { VerdictBadge } from "./VerdictBadge";

interface SubmissionReportProps {
  submission: SubmissionDetail | null;
  loading: boolean;
}

function formatMemory(kb: number | null): string {
  if (kb === null) return "—";
  if (kb >= 1024) {
    return `${(kb / 1024).toFixed(2)} MiB (${kb} KB)`;
  }
  return `${kb} KB`;
}

function formatTime(ms: number | null): string {
  if (ms === null) return "—";
  return `${ms} ms`;
}

export function SubmissionReport({ submission, loading }: SubmissionReportProps) {
  if (!submission && !loading) {
    return (
      <div className="rounded-xl border border-slate-800 bg-slate-900/60 p-6 text-center text-sm text-slate-400">
        Wyślij rozwiązanie powyżej lub kliknij wiersz w historii zgłoszeń, aby zobaczyć szczegółowy raport testów z sandboksa <code className="text-slate-300">isolate</code>.
      </div>
    );
  }

  if (!submission && loading) {
    return (
      <div className="rounded-xl border border-slate-800 bg-slate-900/60 p-6 text-center text-sm text-slate-400 animate-pulse">
        Ładowanie raportu zgłoszenia...
      </div>
    );
  }

  if (!submission) return null;

  const isInProgress =
    submission.status === "PENDING" || submission.status === "RUNNING";

  return (
    <div className="rounded-xl border border-slate-800 bg-slate-900/80 shadow-lg overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800 bg-slate-900 px-4 py-3">
        <div className="flex flex-wrap items-center gap-3">
          <h3 className="text-sm font-semibold text-slate-100">
            Raport zgłoszenia <span className="font-mono text-sky-400">#{submission.id}</span>
          </h3>
          <VerdictBadge status={submission.status} showDescription />
        </div>
        <span className="text-xs text-slate-500 font-mono">
          {new Date(submission.created_at).toLocaleString("pl-PL")}
        </span>
      </div>

      <div className="grid grid-cols-2 sm:grid-cols-3 gap-3 border-b border-slate-800/80 bg-slate-950/50 px-4 py-3 text-xs">
        <div>
          <span className="block text-slate-500">Maks. czas CPU</span>
          <span className="font-mono text-sm font-medium text-slate-200">
            {formatTime(submission.execution_time_ms)}
          </span>
        </div>
        <div>
          <span className="block text-slate-500">Szczyt pamięci (cgroups v2)</span>
          <span className="font-mono text-sm font-medium text-slate-200">
            {formatMemory(submission.memory_kb)}
          </span>
        </div>
        <div className="col-span-2 sm:col-span-1">
          <span className="block text-slate-500">Sprawdzone testy</span>
          <span className="font-mono text-sm font-medium text-slate-200">
            {submission.test_results.filter((t) => t.status === "OK").length} /{" "}
            {submission.test_results.length} OK
          </span>
        </div>
      </div>

      {isInProgress && (
        <div className="border-b border-sky-500/25 bg-sky-500/10 px-4 py-2.5 text-xs text-sky-200 flex items-center gap-2">
          <span className="h-2 w-2 rounded-full bg-sky-400 animate-ping" />
          Trwa sprawdzanie w piaskownicy <code className="font-mono">isolate --cg</code> — wyniki testów odświeżają się na żywo...
        </div>
      )}

      {submission.compiler_output && (
        <div className="border-b border-slate-800 p-4 bg-slate-950/70">
          <div className="mb-1.5 text-xs font-semibold uppercase tracking-wider text-slate-400">
            Komunikaty kompilatora
          </div>
          <pre className="max-h-48 overflow-auto rounded-lg border border-red-500/25 bg-slate-950 p-3 text-xs leading-relaxed text-red-200 whitespace-pre-wrap">
            {submission.compiler_output}
          </pre>
        </div>
      )}

      {submission.test_results.length > 0 ? (
        <div className="overflow-x-auto">
          <table className="w-full text-left text-xs">
            <thead className="border-b border-slate-800 bg-slate-900/70 text-slate-400 uppercase tracking-wider">
              <tr>
                <th className="px-4 py-2.5 w-12">#</th>
                <th className="px-4 py-2.5">Przypadek testowy</th>
                <th className="px-4 py-2.5">Werdykt</th>
                <th className="px-4 py-2.5 text-right">Czas CPU</th>
                <th className="px-4 py-2.5 text-right">Pamięć (cg-mem)</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/60">
              {submission.test_results.map((tr) => (
                <tr
                  key={tr.test_case_id}
                  className="hover:bg-slate-800/30 transition-colors"
                >
                  <td className="px-4 py-2.5 font-mono text-slate-500 align-top">
                    {tr.ordinal}
                  </td>
                  <td className="px-4 py-2.5 align-top">
                    <div className="font-medium text-slate-200">{tr.test_name}</div>
                    {tr.diagnostic && (
                      <div className="mt-1 font-mono text-[11px] text-orange-300 bg-orange-500/10 border border-orange-500/25 rounded px-2 py-0.5 inline-block">
                        {tr.diagnostic}
                      </div>
                    )}
                  </td>
                  <td className="px-4 py-2.5 align-top">
                    <VerdictBadge status={tr.status} />
                  </td>
                  <td className="px-4 py-2.5 text-right font-mono text-slate-300 align-top">
                    {formatTime(tr.execution_time_ms)}
                  </td>
                  <td className="px-4 py-2.5 text-right font-mono text-slate-300 align-top">
                    {tr.memory_kb !== null ? `${tr.memory_kb} KB` : "—"}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        !isInProgress &&
        submission.status !== "CE" && (
          <div className="p-4 text-xs text-slate-500">
            Brak zapisanych wyników cząstkowych dla tego zgłoszenia.
          </div>
        )
      )}
    </div>
  );
}
