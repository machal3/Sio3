import { cpp } from "@codemirror/lang-cpp";
import { Prec } from "@codemirror/state";
import { oneDark } from "@codemirror/theme-one-dark";
import { keymap } from "@codemirror/view";
import CodeMirror from "@uiw/react-codemirror";
import { ChevronDown, FileUp, RotateCcw, Send } from "lucide-react";
import { useMemo, useRef } from "react";
import type { ThemeMode } from "../storage";
import type { EvalMode, SubmissionDetail } from "../types";
import { ResultDrawer } from "./ResultDrawer";

interface CodeWorkspaceProps {
  code: string;
  evalMode: EvalMode;
  theme: ThemeMode;
  isSubmitting: boolean;
  restoredNotice: string | null;
  onChange: (value: string) => void;
  onReset: () => void;
  onSubmit: () => void;
  drawerOpen: boolean;
  onOpenDrawer: () => void;
  onCloseDrawer: () => void;
  activeSubmission: SubmissionDetail | null;
  loadingSubmission: boolean;
}

export function CodeWorkspace({
  code,
  evalMode,
  theme,
  isSubmitting,
  restoredNotice,
  onChange,
  onReset,
  onSubmit,
  drawerOpen,
  onOpenDrawer,
  onCloseDrawer,
  activeSubmission,
  loadingSubmission,
}: CodeWorkspaceProps) {
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const submitRef = useRef(onSubmit);
  submitRef.current = onSubmit;

  const isCUnit = evalMode === "c_unit";

  const extensions = useMemo(
    () => [
      cpp(),
      Prec.highest(
        keymap.of([
          {
            key: "Mod-Enter",
            run: () => {
              submitRef.current();
              return true;
            },
          },
        ])
      ),
    ],
    []
  );

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        onChange(reader.result);
      }
    };
    reader.readAsText(file);
    e.target.value = "";
  };

  return (
    <div className="flex h-full min-h-[520px] flex-col bg-white dark:bg-zinc-950">
      {/* Górny pasek narzędzi edytora */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-zinc-200 bg-zinc-50 px-3.5 py-2 dark:border-zinc-800 dark:bg-zinc-900/80">
        <div className="flex flex-wrap items-center gap-2">
          <span
            title={isCUnit ? "gcc · AddressSanitizer i UndefinedBehaviorSanitizer" : "g++ · optymalizacja -O2"}
            className="rounded-md border border-zinc-300 bg-white px-2.5 py-1 font-mono text-xs font-medium text-zinc-800 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200"
          >
            {isCUnit ? "C17" : "C++20"}
          </span>

          {restoredNotice && (
            <span className="rounded-md bg-sky-500/10 border border-sky-500/30 px-2 py-0.5 text-[11px] font-medium text-sky-700 dark:text-sky-300">
              {restoredNotice}
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <input
            ref={fileInputRef}
            type="file"
            accept=".cpp,.cc,.cxx,.c,.h,.hpp"
            onChange={handleFileChange}
            className="hidden"
          />
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 cursor-pointer transition-colors"
          >
            <FileUp className="h-3.5 w-3.5" />
            <span>{isCUnit ? "Wczytaj plik .c" : "Wczytaj plik .cpp"}</span>
          </button>

          <button
            type="button"
            onClick={onReset}
            className="inline-flex items-center gap-1.5 rounded-md border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 cursor-pointer transition-colors"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            <span>Przywróć szablon</span>
          </button>

          <button
            type="button"
            onClick={onSubmit}
            disabled={isSubmitting || !code.trim()}
            className="action gap-2"
          >
            <Send aria-hidden="true" className="size-4" />
            {isSubmitting ? "Wysyłanie…" : "Wyślij rozwiązanie"}
          </button>
          {!drawerOpen && activeSubmission && (
            <button
              type="button"
              onClick={onOpenDrawer}
              className="inline-flex items-center gap-1 font-medium text-sky-600 hover:text-sky-500 dark:text-sky-400 cursor-pointer"
            >
              <ChevronDown className="h-3.5 w-3.5" />
              <span>Ostatni wynik (#{activeSubmission.id})</span>
            </button>
          )}
        </div>
      </div>

      {drawerOpen && (
        <ResultDrawer
          submission={activeSubmission}
          loading={loadingSubmission}
          onClose={onCloseDrawer}
        />
      )}

      {/* Główny obszar edytora kodu */}
      <div className="min-h-72 flex-1 overflow-hidden pw-cm-wrapper">
        <CodeMirror
          value={code}
          height="100%"
          theme={theme === "dark" ? oneDark : "light"}
          extensions={extensions}
          onChange={onChange}
          indentWithTab
          basicSetup={{
            lineNumbers: true,
            highlightActiveLineGutter: true,
            highlightActiveLine: true,
            foldGutter: false,
            bracketMatching: true,
            closeBrackets: true,
            autocompletion: false,
            tabSize: 4,
          }}
        />
      </div>

      <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-t border-zinc-200 bg-zinc-50 px-4 py-2.5 text-xs text-zinc-500 dark:border-zinc-800 dark:bg-zinc-900/90 dark:text-zinc-400">
        <span>Szkic zapisuje się w tej przeglądarce.</span>
        <span>
          <kbd className="rounded border border-zinc-300 bg-white px-1.5 py-0.5 font-mono text-[11px] text-zinc-700 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
            Ctrl / ⌘ + Enter
          </kbd>
          , aby wysłać
        </span>
      </div>
    </div>
  );
}
