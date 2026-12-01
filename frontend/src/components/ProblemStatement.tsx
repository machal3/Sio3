import { Check, Copy } from "lucide-react";
import { useState } from "react";
import { getLanguageMeta, resolveEffectiveLanguages } from "../languages";
import { formatTimeLimit } from "../storage";
import { groupLabel } from "../testGroups";
import type { LanguageId, ProblemDetail } from "../types";
import { MarkdownContent } from "./MarkdownContent";

interface ProblemStatementProps {
  problem: ProblemDetail;
  groupLanguages?: LanguageId[];
  compact?: boolean;
}

export function ProblemStatement({
  problem,
  groupLanguages,
  compact = false,
}: ProblemStatementProps) {
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  const samples = problem.test_cases.filter(
    (tc) => tc.is_sample && tc.sample_input !== undefined
  );

  const effectiveLanguages = resolveEffectiveLanguages(
    problem.eval_mode,
    problem.allowed_languages,
    groupLanguages
  );

  const languageLabel =
    problem.eval_mode === "c_unit"
      ? "C17 · ASan/UBSan"
      : effectiveLanguages
          .map((id) => getLanguageMeta(id).shortLabel)
          .join(", ");

  const handleCopy = async (key: string, text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      window.setTimeout(() => {
        setCopiedKey((prev) => (prev === key ? null : prev));
      }, 1500);
    } catch {
      // Brak dostępu do schowka
    }
  };

  const markdownSource = problem.statement_md || problem.statement;
  // Przy zadaniach „test = grupa” tabela nic nie wnosi.
  const showGroups = problem.groups.some((g) => g.test_count > 1 || g.name);

  return (
    <article className={compact ? "p-4 sm:p-5 space-y-5" : "p-6 sm:p-10 space-y-7"}>
      <header className="border-b border-line pb-4">
        <h1
          className={
            compact
              ? "text-base font-semibold tracking-tight text-ink"
              : "text-xl sm:text-2xl font-semibold tracking-tight text-ink"
          }
        >
          {problem.title}
        </h1>

        <dl className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-[13px] text-ink-soft tabular-nums">
          <div className="inline-flex items-center gap-1.5">
            <dt className="text-ink-muted">Czas:</dt>
            <dd className="font-medium text-ink">{formatTimeLimit(problem.time_limit_ms)}</dd>
          </div>
          <span aria-hidden="true" className="text-line-strong">·</span>
          <div className="inline-flex items-center gap-1.5">
            <dt className="text-ink-muted">Pamięć:</dt>
            <dd className="font-medium text-ink">
              {Math.round(problem.memory_limit_kb / 1024)} MB
            </dd>
          </div>
          <span aria-hidden="true" className="text-line-strong">·</span>
          <div className="inline-flex items-center gap-1.5">
            <dt className="sr-only">Środowisko</dt>
            <dd className="font-medium text-ink">{languageLabel}</dd>
          </div>
          {problem.max_points > 0 && (
            <>
              <span aria-hidden="true" className="text-line-strong">·</span>
              <div className="inline-flex items-center gap-1.5">
                <dt className="sr-only">Punkty</dt>
                <dd>{problem.max_points} pkt</dd>
              </div>
            </>
          )}
          {problem.has_custom_checker && (
            <>
              <span aria-hidden="true" className="text-line-strong">·</span>
              <div className="inline-flex items-center gap-1.5">
                <dt className="sr-only">Sprawdzaczka</dt>
                <dd className="text-accent">testlib.h</dd>
              </div>
            </>
          )}
        </dl>
      </header>

      <MarkdownContent
        source={markdownSource}
        className={compact ? "text-[14.5px]" : "text-[15.5px]"}
      />

      {problem.max_points > 0 && (
        <section aria-labelledby="scoring-title" className="space-y-3 border-t border-line pt-6 text-sm">
          <h2 id="scoring-title" className="text-base font-semibold tracking-tight text-ink">
            Ocenianie
          </h2>
          {showGroups && (
            <div className="overflow-x-auto">
              <table className="w-full max-w-md text-left text-[13px] tabular-nums">
                <thead className="text-ink-muted">
                  <tr className="border-b border-line">
                    <th className="py-1.5 pr-4 font-medium">Podzadanie</th>
                    <th className="py-1.5 pr-4 text-right font-medium">Testy</th>
                    <th className="py-1.5 text-right font-medium">Punkty</th>
                  </tr>
                </thead>
                <tbody className="divide-y divide-line">
                  {problem.groups.map((g) => (
                    <tr key={g.id}>
                      <td className="py-1.5 pr-4 text-ink">{groupLabel(g.number, g.name)}</td>
                      <td className="py-1.5 pr-4 text-right text-ink-muted">{g.test_count}</td>
                      <td className="py-1.5 text-right font-medium text-ink">{g.points}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <p className="text-[13px] leading-relaxed text-ink-muted">
            {showGroups
              ? "Punkty za podzadanie otrzymasz tylko wtedy, gdy rozwiązanie przejdzie wszystkie jego testy. Po pierwszym niezaliczonym teście pozostałe testy podzadania nie są sprawdzane."
              : "Punkty otrzymasz tylko wtedy, gdy rozwiązanie przejdzie wszystkie testy."}
          </p>
        </section>
      )}

      {samples.length > 0 && (
        <section className="space-y-3.5 border-t border-line pt-6">
          <h2 className="text-base font-semibold tracking-tight text-ink">
            {samples.length > 1 ? "Przykłady" : "Przykład"}
          </h2>

          <div className="space-y-3.5">
            {samples.map((sample, idx) => {
              const rawInput = sample.sample_input ?? "";
              const rawOutput = sample.sample_output ?? "";
              const inKey = `in-${sample.id}`;
              const outKey = `out-${sample.id}`;

              return (
                <div
                  key={sample.id}
                  className={
                    compact
                      ? "grid grid-cols-1 gap-2.5"
                      : "grid grid-cols-1 gap-3 sm:grid-cols-2"
                  }
                >
                  <div className="overflow-hidden rounded-md border border-line bg-code-bg">
                    <div className="flex items-center justify-between border-b border-line bg-subtle/65 px-3 py-1.5">
                      <span className="font-mono text-[11px] font-medium text-ink-soft">
                        Wejście {samples.length > 1 ? `#${idx + 1}` : ""}
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleCopy(inKey, rawInput)}
                        className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-ink-muted transition-colors hover:bg-surface hover:text-ink"
                      >
                        {copiedKey === inKey ? (
                          <>
                            <Check className="size-3 text-emerald-600 dark:text-emerald-400" />
                            <span>Skopiowano</span>
                          </>
                        ) : (
                          <>
                            <Copy className="size-3" />
                            <span>Kopiuj</span>
                          </>
                        )}
                      </button>
                    </div>
                    <pre className="overflow-x-auto p-3 text-[13px] leading-relaxed text-ink">
                      {rawInput.trimEnd() || " "}
                    </pre>
                  </div>

                  <div className="overflow-hidden rounded-md border border-line bg-code-bg">
                    <div className="flex items-center justify-between border-b border-line bg-subtle/65 px-3 py-1.5">
                      <span className="font-mono text-[11px] font-medium text-ink-soft">
                        {problem.has_custom_checker
                          ? "Przykładowe wyjście"
                          : "Wyjście"}{" "}
                        {samples.length > 1 ? `#${idx + 1}` : ""}
                      </span>
                      <button
                        type="button"
                        onClick={() => void handleCopy(outKey, rawOutput)}
                        className="inline-flex cursor-pointer items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-ink-muted transition-colors hover:bg-surface hover:text-ink"
                      >
                        {copiedKey === outKey ? (
                          <>
                            <Check className="size-3 text-emerald-600 dark:text-emerald-400" />
                            <span>Skopiowano</span>
                          </>
                        ) : (
                          <>
                            <Copy className="size-3" />
                            <span>Kopiuj</span>
                          </>
                        )}
                      </button>
                    </div>
                    <pre className="overflow-x-auto p-3 text-[13px] leading-relaxed text-ink">
                      {rawOutput.trimEnd() || " "}
                    </pre>
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      )}
    </article>
  );
}
