import { Check } from "lucide-react";
import {
  DEFAULT_LANGUAGE_IDS,
  SUPPORTED_LANGUAGES,
  getLanguageMeta,
} from "../languages";
import type { EvalMode, LanguageId } from "../types";

export function LanguagePicker({
  value,
  onChange,
  inputName,
  disabled = false,
}: {
  value: LanguageId[];
  onChange: (next: LanguageId[]) => void;
  inputName?: string;
  disabled?: boolean;
}) {
  const selected = new Set<LanguageId>(
    value.length > 0 ? value : DEFAULT_LANGUAGE_IDS
  );

  function toggle(id: LanguageId) {
    if (disabled) return;
    if (selected.has(id)) {
      if (selected.size <= 1) return;
      onChange(
        SUPPORTED_LANGUAGES.map((l) => l.id).filter(
          (l) => l !== id && selected.has(l)
        )
      );
    } else {
      onChange(
        SUPPORTED_LANGUAGES.map((l) => l.id).filter(
          (l) => l === id || selected.has(l)
        )
      );
    }
  }

  return (
    <div className="flex flex-wrap gap-1.5">
      {SUPPORTED_LANGUAGES.map((lang) => {
        const active = selected.has(lang.id);
        const locked = active && selected.size <= 1;
        return (
          <button
            key={lang.id}
            type="button"
            disabled={disabled}
            aria-pressed={active}
            title={
              locked
                ? `${lang.compilerHint} (wymagany co najmniej jeden język)`
                : lang.compilerHint
            }
            onClick={() => toggle(lang.id)}
            className={`inline-flex h-8 cursor-pointer items-center gap-1.5 rounded-md border px-2.5 font-mono text-xs font-medium transition-colors disabled:opacity-50 ${
              active
                ? "border-accent/45 bg-accent-soft text-ink"
                : "border-line bg-surface text-ink-muted hover:border-line-strong hover:text-ink"
            }`}
          >
            {active && <Check className="size-3.5 shrink-0 text-accent" />}
            <span>{lang.label}</span>
          </button>
        );
      })}
      {inputName &&
        Array.from(selected).map((id) => (
          <input key={id} type="hidden" name={inputName} value={id} />
        ))}
    </div>
  );
}

export function ProblemLanguagePicker({
  evalMode,
  groupLanguages,
  value,
  onChange,
  disabled = false,
}: {
  evalMode: EvalMode;
  groupLanguages?: LanguageId[] | null;
  value: LanguageId[] | null;
  onChange: (next: LanguageId[] | null) => void;
  disabled?: boolean;
}) {
  const effectiveGroupLangs: LanguageId[] =
    groupLanguages && groupLanguages.length > 0
      ? groupLanguages
      : DEFAULT_LANGUAGE_IDS;

  if (evalMode === "c_unit") {
    return (
      <div className="grid gap-1.5 text-xs">
        <span className="font-medium text-ink-soft">Dozwolone języki</span>
        <div className="flex items-center gap-2 rounded-md border border-line bg-code-bg/70 px-3 py-2 text-xs text-ink-soft">
          <span className="rounded border border-line bg-surface px-1.5 py-0.5 font-mono text-[11px] font-medium text-ink">
            C17
          </span>
          <span>Tryb testów jednostkowych (harness.c) korzysta wyłącznie z C17.</span>
        </div>
      </div>
    );
  }

  const isCustom = value !== null;

  return (
    <div className="grid gap-2 text-xs">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="font-medium text-ink-soft">Dozwolone języki</span>
        <div
          role="group"
          aria-label="Źródło dozwolonych języków"
          className="inline-flex rounded-md border border-line bg-subtle/70 p-0.5 text-[11px]"
        >
          <button
            type="button"
            disabled={disabled}
            onClick={() => onChange(null)}
            className={`cursor-pointer rounded px-2 py-0.5 font-medium transition-colors ${
              !isCustom
                ? "bg-surface text-ink shadow-2xs"
                : "text-ink-muted hover:text-ink"
            }`}
          >
            Domyślne z grupy
          </button>
          <button
            type="button"
            disabled={disabled}
            onClick={() =>
              onChange(value && value.length > 0 ? value : [...effectiveGroupLangs])
            }
            className={`cursor-pointer rounded px-2 py-0.5 font-medium transition-colors ${
              isCustom
                ? "bg-surface text-ink shadow-2xs"
                : "text-ink-muted hover:text-ink"
            }`}
          >
            Własne dla zadania
          </button>
        </div>
      </div>

      {isCustom ? (
        <LanguagePicker
          value={value}
          onChange={(next) => onChange(next)}
          disabled={disabled}
        />
      ) : (
        <div className="flex flex-wrap items-center gap-1.5 rounded-md border border-line bg-code-bg/60 px-3 py-2 text-xs text-ink-muted">
          <span>Dziedziczone z grupy:</span>
          {effectiveGroupLangs.map((id) => (
            <span
              key={id}
              className="rounded border border-line bg-surface px-1.5 py-0.5 font-mono text-[11px] text-ink-soft"
            >
              {getLanguageMeta(id).label}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}
