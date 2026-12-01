import { cpp } from "@codemirror/lang-cpp";
import { python } from "@codemirror/lang-python";
import { Prec } from "@codemirror/state";
import { oneDark } from "@codemirror/theme-one-dark";
import { EditorView, keymap } from "@codemirror/view";
import CodeMirror from "@uiw/react-codemirror";
import { ChevronDown, FileUp, RotateCcw, Send } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type DragEvent } from "react";
import { getLanguageMeta } from "../languages";
import { formatTimeLimit, type ThemeMode } from "../storage";
import type { EvalMode, LanguageId, SubmissionDetail } from "../types";
import { ResultDrawer } from "./ResultDrawer";
import { VerdictBadge } from "./VerdictBadge";

interface CodeWorkspaceProps {
  code: string;
  starterCode: string;
  evalMode: EvalMode;
  language: LanguageId;
  allowedLanguages: LanguageId[];
  onLanguageChange: (language: LanguageId) => void;
  timeLimitMs: number;
  memoryLimitKb: number;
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

const editorStructureTheme = EditorView.theme({
  "&": {
    backgroundColor: "var(--pw-surface)",
    color: "var(--pw-ink)",
  },
  ".cm-content": {
    padding: "14px 0",
    caretColor: "var(--pw-ink)",
  },
  ".cm-line": {
    padding: "0 18px",
  },
  ".cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--pw-subtle) 65%, transparent)",
  },
  ".cm-gutters": {
    backgroundColor: "var(--pw-code-bg)",
    color: "var(--pw-ink-muted)",
    borderRight: "1px solid var(--pw-line)",
    minWidth: "44px",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    padding: "0 12px 0 8px",
  },
});

export function CodeWorkspace({
  code,
  starterCode,
  evalMode,
  language,
  allowedLanguages,
  onLanguageChange,
  timeLimitMs,
  memoryLimitKb,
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
  const isMac =
    typeof navigator !== "undefined" &&
    /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

  const [confirmReset, setConfirmReset] = useState(false);
  const [draggingFile, setDraggingFile] = useState(false);

  useEffect(() => {
    if (!confirmReset) return;
    const t = window.setTimeout(() => setConfirmReset(false), 3000);
    return () => window.clearTimeout(t);
  }, [confirmReset]);

  useEffect(() => {
    setConfirmReset(false);
  }, [language]);

  const isCUnit = evalMode === "c_unit";
  const langMeta = getLanguageMeta(language);
  const compilerTitle = isCUnit
    ? "gcc -std=c17 -O1 -g -fsanitize=address,undefined"
    : langMeta.compilerHint;
  const isModified = code !== starterCode;

  const extensions = useMemo(
    () => [
      language === "python3" ? python() : cpp(),
      editorStructureTheme,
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
    [language]
  );

  const loadFile = (file: File) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") {
        onChange(reader.result);
        setConfirmReset(false);
      }
    };
    reader.readAsText(file);
  };

  const handleFileChange = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (file) loadFile(file);
    e.target.value = "";
  };

  const handleDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDraggingFile(false);
    const file = e.dataTransfer.files?.[0];
    if (file) loadFile(file);
  };

  const handleResetClick = () => {
    if (!isModified) return;
    if (!confirmReset) {
      setConfirmReset(true);
      return;
    }
    setConfirmReset(false);
    onReset();
  };

  return (
    <div
      className="relative flex h-full min-h-[480px] flex-1 flex-col bg-surface"
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDraggingFile(true);
        }
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
          setDraggingFile(false);
        }
      }}
      onDrop={handleDrop}
    >
      {draggingFile && (
        <div className="pointer-events-none absolute inset-2 z-30 flex items-center justify-center rounded-md border-2 border-dashed border-accent bg-surface/90 backdrop-blur-xs">
          <span className="font-mono text-xs font-medium text-accent">
            Upuść plik źródłowy ({langMeta.primaryExt}), aby wczytać kod
          </span>
        </div>
      )}

      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-line bg-code-bg px-4 py-2.5">
        <div className="flex min-w-0 flex-wrap items-center gap-2.5">
          {allowedLanguages.length > 1 ? (
            <div className="relative">
              <select
                aria-label="Język programowania"
                title={compilerTitle}
                value={language}
                onChange={(e) => onLanguageChange(e.target.value as LanguageId)}
                className="h-8 cursor-pointer appearance-none rounded-md border border-line bg-surface pl-2.5 pr-7 font-mono text-xs font-semibold text-ink transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-none"
              >
                {allowedLanguages.map((id) => {
                  const meta = getLanguageMeta(id);
                  return (
                    <option key={id} value={id}>
                      {meta.label}
                    </option>
                  );
                })}
              </select>
              <ChevronDown
                aria-hidden="true"
                className="pointer-events-none absolute right-2 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted"
              />
            </div>
          ) : (
            <strong
              title={compilerTitle}
              className="font-mono text-xs font-semibold text-ink"
            >
              {langMeta.label}
            </strong>
          )}

          <span className="font-mono text-xs text-ink-muted tabular-nums">
            {formatTimeLimit(timeLimitMs)} ·{" "}
            {Math.round(memoryLimitKb / 1024)} MB
          </span>

          {restoredNotice && (
            <span className="rounded border border-accent/30 bg-accent-soft px-2 py-0.5 text-[11px] font-medium text-accent">
              {restoredNotice}
            </span>
          )}
        </div>

        <div className="ml-auto flex flex-wrap items-center gap-2">
          {!drawerOpen && activeSubmission && (
            <button
              type="button"
              onClick={onOpenDrawer}
              title="Pokaż ostatni wynik"
              className="inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border border-line bg-surface px-2.5 text-xs font-mono text-ink-soft transition-colors hover:border-line-strong hover:text-ink"
            >
              <VerdictBadge status={activeSubmission.status} size="sm" />
              <span>#{activeSubmission.id}</span>
            </button>
          )}

          <input
            ref={fileInputRef}
            type="file"
            accept={langMeta.acceptExt}
            onChange={handleFileChange}
            className="hidden"
          />
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            title={`Wczytaj plik ${langMeta.primaryExt} z dysku`}
            className="btn-secondary !h-8 !px-3 !text-xs"
          >
            <FileUp className="size-3.5 text-ink-muted" />
            <span className="hidden sm:inline">Wczytaj plik</span>
          </button>

          <button
            type="button"
            onClick={handleResetClick}
            disabled={!isModified}
            title="Przywróć kod początkowy"
            className={`btn-ghost !h-8 !px-2.5 !text-xs ${
              confirmReset
                ? "!bg-amber-500/12 !text-amber-800 dark:!text-amber-300"
                : ""
            }`}
          >
            <RotateCcw className="size-3.5" />
            <span className="hidden sm:inline">
              {confirmReset ? "Potwierdź" : "Szablon"}
            </span>
          </button>

          <button
            type="button"
            onClick={onSubmit}
            disabled={isSubmitting || !code.trim()}
            title="Wyślij rozwiązanie (Ctrl / ⌘ + Enter)"
            className="btn-primary !h-8 !px-3.5 !text-xs"
          >
            <Send aria-hidden="true" className="size-3.5" />
            <span>{isSubmitting ? "Wysyłanie…" : "Wyślij"}</span>
            <kbd className="ml-0.5 hidden rounded bg-white/15 px-1.5 py-0.5 font-mono text-[10px] font-normal opacity-80 dark:bg-black/15 md:inline">
              {isMac ? "⌘↵" : "Ctrl+↵"}
            </kbd>
          </button>
        </div>
      </div>

      {drawerOpen && (
        <ResultDrawer
          submission={activeSubmission}
          loading={loadingSubmission}
          onClose={onCloseDrawer}
        />
      )}

      <div className="min-h-80 flex-1 overflow-hidden pw-cm-wrapper">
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
    </div>
  );
}
