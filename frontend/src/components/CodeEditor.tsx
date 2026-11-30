import { useRef, type KeyboardEvent } from "react";
import type { EvalMode } from "../types";

interface CodeEditorProps {
  code: string;
  evalMode: EvalMode;
  hasCustomChecker: boolean;
  onChange: (nextCode: string) => void;
  onSubmit: () => void;
  isSubmitting: boolean;
  onResetTemplate: () => void;
}

const MAX_BYTES = 256 * 1024;

export function CodeEditor({
  code,
  evalMode,
  hasCustomChecker,
  onChange,
  onSubmit,
  isSubmitting,
  onResetTemplate,
}: CodeEditorProps) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const gutterRef = useRef<HTMLDivElement | null>(null);

  const lineCount = Math.max(1, code.split("\n").length);
  const byteSize = new TextEncoder().encode(code).length;
  const overLimit = byteSize > MAX_BYTES;

  const isCUnit = evalMode === "c_unit";

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      if (!isSubmitting && code.trim().length > 0 && !overLimit) {
        onSubmit();
      }
      return;
    }

    if (e.key === "Tab") {
      e.preventDefault();
      const el = e.currentTarget;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      const next = code.slice(0, start) + "    " + code.slice(end);
      onChange(next);
      requestAnimationFrame(() => {
        if (textareaRef.current) {
          textareaRef.current.selectionStart = start + 4;
          textareaRef.current.selectionEnd = start + 4;
        }
      });
    }
  };

  const syncScroll = () => {
    if (textareaRef.current && gutterRef.current) {
      gutterRef.current.scrollTop = textareaRef.current.scrollTop;
    }
  };

  return (
    <div className="flex flex-col rounded-xl border border-slate-800 bg-slate-900/80 shadow-lg overflow-hidden">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-800 bg-slate-900 px-4 py-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-semibold text-slate-200">
            {isCUnit ? "Moduł C17 (bez main)" : "Rozwiązanie C++20"}
          </span>
          <span className="rounded bg-slate-800 px-2 py-0.5 text-xs font-mono text-slate-300 border border-slate-700/70">
            {isCUnit
              ? "gcc -O1 -g -std=c17 -fsanitize=address,undefined"
              : "g++ -O2 -std=c++20"}
          </span>
          {hasCustomChecker && (
            <span className="rounded bg-indigo-500/15 px-2 py-0.5 text-xs font-mono text-indigo-300 border border-indigo-500/35">
              testlib.h
            </span>
          )}
          {isCUnit && (
            <span className="rounded bg-teal-500/15 px-2 py-0.5 text-xs font-mono text-teal-300 border border-teal-500/35">
              + harness.c
            </span>
          )}
        </div>
        <div className="flex items-center gap-3">
          <button
            type="button"
            onClick={onResetTemplate}
            className="text-xs text-slate-400 hover:text-sky-300 transition-colors cursor-pointer"
          >
            Przywróć szablon startowy
          </button>
          <span
            className={`text-xs font-mono ${
              overLimit ? "text-rose-400 font-semibold" : "text-slate-500"
            }`}
          >
            {(byteSize / 1024).toFixed(1)} / 256.0 KiB
          </span>
        </div>
      </div>

      <div className="relative flex h-80 sm:h-96 bg-slate-950">
        <div
          ref={gutterRef}
          aria-hidden="true"
          className="select-none overflow-hidden border-r border-slate-800/80 bg-slate-900/50 py-3 px-3 text-right font-mono text-xs leading-6 text-slate-600"
        >
          {Array.from({ length: lineCount }, (_, idx) => (
            <div key={idx + 1}>{idx + 1}</div>
          ))}
        </div>
        <textarea
          ref={textareaRef}
          value={code}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={handleKeyDown}
          onScroll={syncScroll}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          placeholder={
            isCUnit
              ? "/* Zaimplementuj wymaganą funkcję w C17... */"
              : "// Wpisz kod rozwiązania w C++20..."
          }
          className="code-font flex-1 resize-none bg-transparent p-3 text-sm leading-6 text-slate-100 placeholder-slate-600 focus:outline-none overflow-auto whitespace-pre"
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-800 bg-slate-900 px-4 py-3">
        <span className="text-xs text-slate-500">
          Skrót:{" "}
          <kbd className="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-slate-300">
            Ctrl
          </kbd>{" "}
          +{" "}
          <kbd className="rounded bg-slate-800 px-1.5 py-0.5 font-mono text-slate-300">
            Enter
          </kbd>{" "}
          wysyła zgłoszenie
        </span>
        <button
          type="button"
          disabled={isSubmitting || code.trim().length === 0 || overLimit}
          onClick={onSubmit}
          className="inline-flex items-center gap-2 rounded-lg bg-sky-600 px-4 py-2 text-sm font-semibold text-white shadow-sm hover:bg-sky-500 disabled:cursor-not-allowed disabled:opacity-50 transition-colors cursor-pointer"
        >
          {isSubmitting ? "Wysyłanie..." : "Wyślij do sprawdzenia"}
        </button>
      </div>
    </div>
  );
}
