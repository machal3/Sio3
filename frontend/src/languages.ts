import type { EvalMode, LanguageId } from "./types";

export interface LanguageOption {
  id: LanguageId;
  label: string;
  shortLabel: string;
  compilerHint: string;
  acceptExt: string;
  primaryExt: string;
  defaultTemplate: string;
}

export const SUPPORTED_LANGUAGES: LanguageOption[] = [
  {
    id: "cpp20",
    label: "C++20",
    shortLabel: "C++20",
    compilerHint: "g++ -O2 -std=c++20",
    acceptExt: ".cpp,.cc,.cxx,.hpp,.h",
    primaryExt: ".cpp",
    defaultTemplate: `#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    return 0;
}
`,
  },
  {
    id: "cpp17",
    label: "C++17",
    shortLabel: "C++17",
    compilerHint: "g++ -O2 -std=c++17",
    acceptExt: ".cpp,.cc,.cxx,.hpp,.h",
    primaryExt: ".cpp",
    defaultTemplate: `#include <iostream>

int main() {
    std::ios::sync_with_stdio(false);
    std::cin.tie(nullptr);

    return 0;
}
`,
  },
  {
    id: "c17",
    label: "C17",
    shortLabel: "C17",
    compilerHint: "gcc -O2 -std=c17 -lm",
    acceptExt: ".c,.h",
    primaryExt: ".c",
    defaultTemplate: `#include <stdio.h>

int main(void) {

    return 0;
}
`,
  },
  {
    id: "python3",
    label: "Python 3",
    shortLabel: "Python 3",
    compilerHint: "python3 -I -B",
    acceptExt: ".py",
    primaryExt: ".py",
    defaultTemplate: `import sys


def main():
    data = sys.stdin.read().split()
    if not data:
        return


if __name__ == "__main__":
    main()
`,
  },
];

export const DEFAULT_LANGUAGE_IDS: LanguageId[] = SUPPORTED_LANGUAGES.map(
  (l) => l.id
);

const LANGUAGE_MAP = new Map<string, LanguageOption>(
  SUPPORTED_LANGUAGES.map((l) => [l.id, l])
);

export function getLanguageMeta(id?: string | null): LanguageOption {
  if (id && LANGUAGE_MAP.has(id)) {
    return LANGUAGE_MAP.get(id)!;
  }
  return SUPPORTED_LANGUAGES[0];
}

export function resolveEffectiveLanguages(
  evalMode: EvalMode,
  problemLanguages?: LanguageId[] | null,
  groupLanguages?: LanguageId[] | null
): LanguageId[] {
  if (evalMode === "c_unit") {
    return ["c17"];
  }
  if (problemLanguages && problemLanguages.length > 0) {
    return problemLanguages;
  }
  if (groupLanguages && groupLanguages.length > 0) {
    return groupLanguages;
  }
  return [...DEFAULT_LANGUAGE_IDS];
}

export function starterCodeForLanguage(
  language: LanguageId,
  evalMode: EvalMode,
  problemStarterCode?: string
): string {
  if (evalMode === "c_unit") {
    return problemStarterCode?.trim()
      ? problemStarterCode
      : getLanguageMeta("c17").defaultTemplate;
  }
  if (
    (language === "cpp20" || language === "cpp17") &&
    problemStarterCode?.trim()
  ) {
    return problemStarterCode;
  }
  return getLanguageMeta(language).defaultTemplate;
}
