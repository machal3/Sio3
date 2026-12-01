import { ArrowUpRight, BookOpen, ChevronDown, Code2, Search } from "lucide-react";
import { useEffect, useState } from "react";
import { Link, useLocation, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { BackLink } from "../components/BackLink";
import { ProblemProgressBadge } from "../components/ProblemProgressBadge";
import { ProblemStatement } from "../components/ProblemStatement";
import { problemPath, solutionPath } from "../navigation";
import {
  readProgressMap,
  setLastProblemId,
  type ThemeMode,
} from "../storage";
import type { GroupDetail } from "../types";
import { useProblemDetail } from "../useProblemDetail";
import { ProblemWorkspacePage } from "./ProblemWorkspacePage";

const STATEMENT_PANE_KEY = "pw_judge_statement_pane";

function readInitialPaneOpen(): boolean {
  try {
    return localStorage.getItem(STATEMENT_PANE_KEY) === "1";
  } catch {
    return false;
  }
}

function quotaClasses(used: number, max: number): string {
  if (used >= max) {
    return "border-red-700/25 bg-red-600/10 text-red-800 dark:border-red-400/25 dark:bg-red-400/10 dark:text-red-300";
  }
  if (used * 2 >= max) {
    return "border-amber-700/30 bg-amber-500/12 text-amber-900 dark:border-amber-400/25 dark:bg-amber-400/10 dark:text-amber-300";
  }
  return "border-emerald-700/25 bg-emerald-600/10 text-emerald-800 dark:border-emerald-400/25 dark:bg-emerald-400/10 dark:text-emerald-300";
}

export function SubmissionPanel({
  group,
  theme,
}: {
  group?: GroupDetail;
  theme: ThemeMode;
}) {
  const navigate = useNavigate();
  const { id } = useParams();
  const [params] = useSearchParams();
  const [search, setSearch] = useState("");

  const explicitRequested = group ? params.get("problem") ?? id : id;

  // Bez wskazanego zadania (np. „Wyślij” w nagłówku) zawsze pokazujemy listę zadań do wyboru.
  const selected =
    group && explicitRequested
      ? group.problems.find((problem) => String(problem.id) === explicitRequested)
      : undefined;

  const problemId = group ? selected?.id : Number(explicitRequested);

  useEffect(() => {
    if (
      problemId !== undefined &&
      Number.isSafeInteger(problemId) &&
      problemId > 0
    ) {
      setLastProblemId(problemId, group?.slug);
    }
  }, [problemId, group?.slug]);

  const backPath = group
    ? `/groups/${encodeURIComponent(group.slug)}`
    : "/problems";

  if (problemId !== undefined) {
    return (
      <section className="mx-auto flex w-full max-w-6xl flex-1 flex-col gap-4 px-4 py-5 sm:px-6">
        <SelectedSolution
          key={problemId}
          problemId={problemId}
          group={group}
          backPath={backPath}
          theme={theme}
        />
      </section>
    );
  }

  const progress = readProgressMap();

  return (
    <section className="mx-auto w-full max-w-6xl space-y-4 px-4 py-6 sm:px-6">
      {explicitRequested && (
        <p
          role="alert"
          className="rounded-md border border-amber-700/30 bg-amber-500/10 px-4 py-2.5 text-xs text-amber-900 dark:border-amber-400/30 dark:text-amber-300"
        >
          Wskazane zadanie nie należy do tej grupy. Wybierz zadanie z listy poniżej.
        </p>
      )}

      {group && group.problems.length > 0 ? (
        <div className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h1 className="text-sm font-semibold text-ink">Wybierz zadanie</h1>
            <div className="relative w-full sm:w-72">
              <Search
                aria-hidden="true"
                className="pointer-events-none absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted"
              />
              <input
                type="search"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Szukaj zadania…"
                aria-label="Szukaj zadania"
                autoFocus
                className="field w-full !h-8 pl-8 !text-xs"
              />
            </div>
          </div>
          <ProblemPicker group={group} search={search} progress={progress} onPick={(id) => navigate(solutionPath(group.slug, id))} />
        </div>
      ) : (
        <div className="sheet p-8 text-center text-sm text-ink-muted">
          W tej grupie nie opublikowano jeszcze żadnych zadań.
        </div>
      )}
    </section>
  );
}

function SelectedSolution({
  problemId,
  group,
  backPath,
  theme,
}: {
  problemId: number;
  group?: GroupDetail;
  backPath: string;
  theme: ThemeMode;
}) {
  const navigate = useNavigate();
  const location = useLocation();
  const { problem, error } = useProblemDetail(problemId);
  // Wejście z treści zadania wraca do treści, a z zakładki „Wyślij” do listy zadań.
  const returnPath = location.state?.fromStatement
    ? problemPath(problemId, group?.slug)
    : group
      ? solutionPath(group.slug)
      : backPath;
  const [statementOpen, setStatementOpen] = useState(readInitialPaneOpen);
  const [usedSubmissions, setUsedSubmissions] = useState<number | null>(null);

  useEffect(() => {
    setUsedSubmissions(problem ? problem.my_submissions : null);
  }, [problem?.id, problem?.my_submissions]);

  const toggleStatement = () => {
    setStatementOpen((prev) => {
      const next = !prev;
      try {
        localStorage.setItem(STATEMENT_PANE_KEY, next ? "1" : "0");
      } catch {
        // Ignorujemy brak dostępu do localStorage
      }
      return next;
    });
  };

  const categories = new Map<number, GroupDetail["problems"]>();
  for (const p of group?.problems ?? []) {
    const tasks = categories.get(p.category_id) ?? [];
    tasks.push(p);
    categories.set(p.category_id, tasks);
  }

  const fullStatementUrl = problem
    ? problemPath(problem.id, group?.slug)
    : backPath;

  const displayedUsed = usedSubmissions ?? problem?.my_submissions ?? 0;
  const maxSubs = problem?.max_submissions_per_user ?? null;

  return (
    <>
      <header className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2.5">
          <BackLink to={returnPath} />

          {group && group.problems.length > 0 ? (
            <div className="relative min-w-0 flex-1 sm:max-w-md">
              <select
                aria-label="Zadanie"
                className="h-9 w-full cursor-pointer appearance-none truncate rounded-md border border-line bg-surface pl-3 pr-8 text-[13px] font-medium text-ink transition-colors hover:border-line-strong focus-visible:border-accent focus-visible:outline-none"
                value={problemId}
                onChange={(event) =>
                  navigate(solutionPath(group.slug, Number(event.target.value)), {
                    preventScrollReset: true,
                  })
                }
              >
                {group.categories.length > 1
                  ? group.categories.map((category) => {
                      const tasks = categories.get(category.id);
                      return (
                        tasks &&
                        tasks.length > 0 && (
                          <optgroup key={category.id} label={category.name}>
                            {tasks.map((item) => (
                              <option key={item.id} value={item.id}>
                                {item.title}
                              </option>
                            ))}
                          </optgroup>
                        )
                      );
                    })
                  : group.problems.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.title}
                      </option>
                    ))}
              </select>
              <ChevronDown
                aria-hidden="true"
                className="pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 text-ink-muted"
              />
            </div>
          ) : (
            problem && (
              <h1 className="min-w-0 truncate text-base font-semibold text-ink">
                {problem.title}
              </h1>
            )
          )}
        </div>

        {problem && (
          <div className="flex shrink-0 items-center gap-2.5">
            {maxSubs !== null && maxSubs > 0 && (
              <span
                title={`Wykorzystane zgłoszenia: ${displayedUsed} z ${maxSubs}`}
                className={`inline-flex h-9 items-center rounded-md border px-2.5 font-mono text-xs font-medium tabular-nums ${quotaClasses(
                  displayedUsed,
                  maxSubs
                )}`}
              >
                {displayedUsed}/{maxSubs}
              </span>
            )}

            <div className="inline-flex h-9 items-center rounded-md border border-line bg-surface">
              <button
                type="button"
                onClick={toggleStatement}
                aria-pressed={statementOpen}
                title={
                  statementOpen
                    ? "Ukryj podgląd treści"
                    : "Pokaż treść zadania obok edytora"
                }
                className={`inline-flex h-full cursor-pointer items-center gap-1.5 rounded-l-[5px] px-3 text-[13px] font-medium transition-colors ${
                  statementOpen
                    ? "bg-subtle text-ink"
                    : "text-ink-soft hover:bg-subtle/60 hover:text-ink"
                }`}
              >
                <BookOpen className="size-3.5" />
                <span>Treść</span>
              </button>
              <Link
                to={fullStatementUrl}
                title="Otwórz pełną stronę zadania"
                aria-label="Otwórz pełną stronę zadania"
                className="inline-flex h-full items-center justify-center rounded-r-[5px] border-l border-line px-2 text-ink-muted transition-colors hover:bg-subtle/60 hover:text-ink"
              >
                <ArrowUpRight className="size-3.5" />
              </Link>
            </div>
          </div>
        )}
      </header>

      {error ? (
        <p
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 p-4 text-sm text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </p>
      ) : !problem ? (
        <div className="sheet flex flex-1 items-center justify-center p-10 text-sm text-ink-muted">
          Ładowanie środowiska…
        </div>
      ) : (
        <div className="sheet flex min-h-[520px] flex-1 flex-col overflow-hidden lg:h-[calc(100dvh-8.75rem)] lg:min-h-0 lg:flex-row">
          {statementOpen && (
            <aside className="max-h-80 overflow-y-auto border-b border-line bg-surface lg:h-full lg:max-h-none lg:w-[42%] lg:shrink-0 lg:border-b-0 lg:border-r">
              <ProblemStatement
                problem={problem}
                groupLanguages={group?.allowed_languages}
                compact
              />
            </aside>
          )}

          <div className="flex min-w-0 flex-1 flex-col">
            <ProblemWorkspacePage
              problem={problem}
              theme={theme}
              groupId={group?.id}
              groupLanguages={group?.allowed_languages}
              onSubmissionCreated={() =>
                setUsedSubmissions((n) => (n ?? problem.my_submissions) + 1)
              }
            />
          </div>
        </div>
      )}
    </>
  );
}

/** Kompaktowa lista zadań grupy podzielona na kategorie, filtrowana wyszukiwarką. */
function ProblemPicker({
  group,
  search,
  progress,
  onPick,
}: {
  group: GroupDetail;
  search: string;
  progress: ReturnType<typeof readProgressMap>;
  onPick: (problemId: number) => void;
}) {
  const q = search.trim().toLocaleLowerCase("pl");
  const matching = group.problems.filter(
    (p) => !q || p.title.toLocaleLowerCase("pl").includes(q) || `#${p.id}`.includes(q)
  );
  const categories = [...group.categories].sort(
    (a, b) => (a.display_order ?? 0) - (b.display_order ?? 0) || a.id - b.id
  );
  const known = new Set(categories.map((c) => c.id));
  const sections = [
    ...categories.map((c) => ({
      key: c.id,
      name: c.name,
      problems: matching.filter((p) => p.category_id === c.id),
    })),
    { key: -1, name: "Inne", problems: matching.filter((p) => !known.has(p.category_id)) },
  ].filter((section) => section.problems.length > 0);
  const showHeadings = sections.length > 1 || categories.length > 1;

  if (sections.length === 0) {
    return (
      <p className="sheet px-4 py-6 text-center text-xs text-ink-muted">
        Brak zadań pasujących do „{search.trim()}”.
      </p>
    );
  }

  return (
    <div className="sheet overflow-hidden">
      {sections.map((section) => (
        <section key={section.key} className="border-t border-line first:border-t-0">
          {showHeadings && (
            <h2 className="flex items-center justify-between bg-code-bg px-4 py-1.5 text-[11px] font-semibold uppercase tracking-wide text-ink-muted">
              <span className="truncate">{section.name}</span>
              <span className="font-normal tabular-nums">{section.problems.length}</span>
            </h2>
          )}
          <ul className="divide-y divide-line">
            {section.problems.map((problem) => (
              <li key={problem.id}>
                <button
                  type="button"
                  onClick={() => onPick(problem.id)}
                  className="flex w-full cursor-pointer items-center justify-between gap-3 px-4 py-2 text-left transition-colors hover:bg-subtle/50"
                >
                  <span className="flex min-w-0 items-center gap-2.5">
                    <ProblemProgressBadge
                      state={progress[String(problem.id)]?.state ?? null}
                      compact
                    />
                    <span className="truncate text-[13px] font-medium text-ink">{problem.title}</span>
                  </span>
                  <Code2 className="size-3.5 shrink-0 text-ink-muted" />
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
