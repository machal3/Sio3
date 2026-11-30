import { BookOpen } from "lucide-react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { problemPath, solutionPath } from "../navigation";
import type { ThemeMode } from "../storage";
import type { GroupDetail } from "../types";
import { useProblemDetail } from "../useProblemDetail";
import { ProblemWorkspacePage } from "./ProblemWorkspacePage";

export function SubmissionPanel({ group, theme }: { group?: GroupDetail; theme: ThemeMode }) {
  const navigate = useNavigate();
  const { id } = useParams();
  const [params] = useSearchParams();
  const requested = group ? params.get("problem") ?? id : id;
  const selected = group?.problems.find(problem => String(problem.id) === requested);
  const problemId = group ? selected?.id : Number(requested);
  const categories = new Map<number, GroupDetail["problems"]>();
  for (const problem of group?.problems ?? []) {
    const tasks = categories.get(problem.category_id) ?? [];
    tasks.push(problem);
    categories.set(problem.category_id, tasks);
  }

  return (
    <section className="mx-auto flex w-full max-w-6xl flex-col gap-4 px-4 py-5 sm:px-6 lg:min-h-[calc(100dvh-56px)]">
      <header>
        <h1 className="text-2xl font-bold tracking-tight">Wyślij rozwiązanie</h1>
        {group && <p className="text-sm text-zinc-500 dark:text-zinc-400">{group.name}</p>}
      </header>
      {group && group.problems.length > 0 && (
        <div className="group-panel flex flex-wrap items-end gap-3 !p-4">
          <label className="grid min-w-0 flex-auto gap-1 text-sm font-medium sm:max-w-md">
            Zadanie
            <select
              className="h-10 w-full rounded-lg border border-zinc-300 bg-white px-3 text-sm focus-visible:outline-2 focus-visible:outline-sky-600 dark:scheme-dark dark:border-zinc-700 dark:bg-zinc-950 dark:focus-visible:outline-sky-400"
              value={selected?.id ?? ""}
              onChange={event => navigate(solutionPath(group.slug, Number(event.target.value)), { preventScrollReset: true })}
            >
              <option value="" disabled>Wybierz zadanie</option>
              {group.categories.map(category => {
                const tasks = categories.get(category.id);
                return tasks && (
                  <optgroup key={category.id} label={category.name}>
                    {tasks.map(problem => <option key={problem.id} value={problem.id}>{problem.title}</option>)}
                  </optgroup>
                );
              })}
            </select>
          </label>
          {selected && <StatementLink problemId={selected.id} groupSlug={group.slug} />}
        </div>
      )}
      {problemId !== undefined ? (
        <SelectedSolution key={problemId} problemId={problemId} group={group} theme={theme} />
      ) : (
        <p role={requested ? "alert" : undefined} className="rounded-xl border border-dashed border-zinc-300 p-6 text-sm text-zinc-600 dark:border-zinc-800 dark:text-zinc-400">
          {requested ? "Brak wybranego zadania w tej grupie."
            : group?.problems.length ? "Wybierz zadanie, aby rozpocząć pracę nad rozwiązaniem."
            : "W tej grupie nie ma jeszcze zadań."}
        </p>
      )}
    </section>
  );
}

function SelectedSolution({ problemId, group, theme }: { problemId: number; group?: GroupDetail; theme: ThemeMode }) {
  const { problem, error } = useProblemDetail(problemId);
  if (error) return <p role="alert" className="rounded-lg border border-red-500/40 bg-red-500/10 p-4 text-sm text-red-700 dark:text-red-300">{error}</p>;
  if (!problem) return <p role="status" className="text-sm text-zinc-500 dark:text-zinc-400">Ładowanie zadania…</p>;

  return (
    <>
      {!group && <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-lg font-semibold">{problem.title}</h2>
        <StatementLink problemId={problem.id} />
      </div>}
      <ProblemWorkspacePage problem={problem} theme={theme} groupId={group?.id} />
    </>
  );
}

function StatementLink({ problemId, groupSlug }: { problemId: number; groupSlug?: string }) {
  return (
    <Link
      to={problemPath(problemId, groupSlug)}
      className="inline-flex h-10 items-center gap-2 rounded-lg border border-zinc-200 px-3 text-sm font-medium hover:bg-zinc-100 dark:border-zinc-700 dark:hover:bg-zinc-800"
    >
      <BookOpen aria-hidden="true" className="size-4 text-zinc-500 dark:text-zinc-400" />
      Treść zadania
    </Link>
  );
}
