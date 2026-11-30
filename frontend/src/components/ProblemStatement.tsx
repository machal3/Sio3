import { Check, Copy } from "lucide-react";
import { useState } from "react";
import ReactMarkdown from "react-markdown";
import rehypeKatex from "rehype-katex";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import type { ProblemDetail } from "../types";

interface ProblemStatementProps {
  problem: ProblemDetail;
}

export function ProblemStatement({ problem }: ProblemStatementProps) {
  const [copiedId, setCopiedId] = useState<number | null>(null);

  const samples = problem.test_cases.filter(
    (tc) => tc.is_sample && tc.sample_input !== undefined
  );

  const languageLabel =
    problem.eval_mode === "c_unit" ? "C17 (ASan + UBSan)" : "C++20";

  const handleCopy = async (id: number, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(id);
      window.setTimeout(() => {
        setCopiedId((prev) => (prev === id ? null : prev));
      }, 1600);
    } catch {
      // Ignorujemy brak dostępu do schowka
    }
  };

  const markdownSource = problem.statement_md || problem.statement;

  return (
    <div className="p-5 lg:p-6 space-y-6">
      <div className="border-b border-zinc-200 dark:border-zinc-800 pb-4">
        <div className="flex items-center gap-2 font-mono text-xs text-sky-600 dark:text-sky-400">
          <span>Zadanie #{problem.id}</span>
          <span>·</span>
          <span>{problem.slug}</span>
        </div>

        <h1 className="mt-1 text-xl font-bold tracking-tight text-zinc-900 dark:text-zinc-100">
          {problem.title}
        </h1>

        <div className="mt-3 flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center rounded-full border border-zinc-200 bg-zinc-100 px-2.5 py-0.5 font-mono text-xs text-zinc-700 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300">
            Limit czasu: {problem.time_limit_ms} ms
          </span>
          <span className="inline-flex items-center rounded-full border border-zinc-200 bg-zinc-100 px-2.5 py-0.5 font-mono text-xs text-zinc-700 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300">
            Limit pamięci: {Math.round(problem.memory_limit_kb / 1024)} MB
          </span>
          <span className="inline-flex items-center rounded-full border border-sky-500/30 bg-sky-500/10 px-2.5 py-0.5 font-mono text-xs text-sky-700 dark:text-sky-300">
            Język: {languageLabel}
          </span>
          {problem.has_custom_checker && (
            <span className="inline-flex items-center rounded-full border border-indigo-500/30 bg-indigo-500/10 px-2.5 py-0.5 font-mono text-xs text-indigo-700 dark:text-indigo-300">
              Sprawdzaczka: testlib.h
            </span>
          )}
        </div>
      </div>

      <div className="pw-markdown text-sm text-zinc-800 dark:text-zinc-200">
        <ReactMarkdown
          remarkPlugins={[remarkGfm, remarkMath]}
          rehypePlugins={[rehypeKatex]}
        >
          {markdownSource}
        </ReactMarkdown>
      </div>

      {samples.length > 0 && (
        <section className="space-y-4 pt-2 border-t border-zinc-200 dark:border-zinc-800">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
            Przykłady wejścia i wyjścia
          </h2>

          {samples.map((sample, idx) => {
            const rawInput = sample.sample_input ?? "";
            const rawOutput = sample.sample_output ?? "";
            const isCopied = copiedId === sample.id;

            return (
              <div
                key={sample.id}
                className="grid grid-cols-1 sm:grid-cols-2 gap-3"
              >
                <div className="rounded-lg border border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-900/70 overflow-hidden">
                  <div className="flex items-center justify-between border-b border-zinc-200 dark:border-zinc-800 px-3 py-1.5 bg-zinc-100/80 dark:bg-zinc-900">
                    <span className="text-xs font-medium text-zinc-600 dark:text-zinc-300">
                      Wejście {samples.length > 1 ? `#${idx + 1}` : ""}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleCopy(sample.id, rawInput)}
                      className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-sky-600 hover:bg-sky-500/10 dark:text-sky-400 cursor-pointer transition-colors"
                    >
                      {isCopied ? (
                        <>
                          <Check className="h-3 w-3" />
                          <span>Skopiowano</span>
                        </>
                      ) : (
                        <>
                          <Copy className="h-3 w-3" />
                          <span>Kopiuj</span>
                        </>
                      )}
                    </button>
                  </div>
                  <pre className="p-3 text-xs leading-relaxed text-zinc-800 dark:text-zinc-200 overflow-x-auto">
                    {rawInput.trimEnd()}
                  </pre>
                </div>

                <div className="rounded-lg border border-zinc-200 bg-zinc-50 dark:border-zinc-800 dark:bg-zinc-900/70 overflow-hidden">
                  <div className="flex items-center justify-between border-b border-zinc-200 dark:border-zinc-800 px-3 py-1.5 bg-zinc-100/80 dark:bg-zinc-900">
                    <span className="text-xs font-medium text-zinc-600 dark:text-zinc-300">
                      {problem.has_custom_checker
                        ? "Przykładowe wyjście"
                        : "Wyjście"}
                    </span>
                  </div>
                  <pre className="p-3 text-xs leading-relaxed text-emerald-700 dark:text-emerald-300 overflow-x-auto">
                    {rawOutput.trimEnd()}
                  </pre>
                </div>
              </div>
            );
          })}
        </section>
      )}
    </div>
  );
}
