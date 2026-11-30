import { ArrowLeft, Send } from "lucide-react";
import { Link, useParams } from "react-router-dom";
import { ProblemStatement } from "../components/ProblemStatement";
import { solutionPath } from "../navigation";
import type { Group } from "../types";
import { useProblemDetail } from "../useProblemDetail";

export function ProblemPage({ group }: { group?: Group }) {
  const { id } = useParams();
  const problemId = Number(id);
  const { problem, error } = useProblemDetail(problemId);
  const listPath = group ? `/groups/${encodeURIComponent(group.slug)}` : "/problems";

  return (
    <section className="mx-auto flex w-full max-w-4xl flex-col gap-4 px-4 py-5 sm:px-6">
      <nav aria-label="Nawigacja zadania" className="flex flex-wrap items-center gap-2">
        <Link
          to={listPath}
          aria-label="Wróć do listy zadań"
          className="inline-flex min-h-9 shrink-0 items-center gap-2 rounded-lg border border-zinc-200 bg-white px-3 text-sm font-medium text-zinc-700 transition-colors hover:bg-zinc-100 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-600 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800 dark:focus-visible:outline-sky-400"
        >
          <ArrowLeft aria-hidden="true" className="size-4" />
          Wróć
        </Link>
        {problem && (
          <Link className="action min-h-9 gap-2" to={solutionPath(group?.slug, problem.id)}>
            <Send aria-hidden="true" className="size-4" /> Wyślij
          </Link>
        )}
        {group && <span className="ml-1 min-w-0 truncate text-sm font-medium text-zinc-500 dark:text-zinc-400" title={group.name}>
          {group.name}
        </span>}
      </nav>
      {error ? (
        <p role="alert" className="rounded-lg border border-red-500/40 bg-red-500/10 p-4 text-sm text-red-700 dark:text-red-300">{error}</p>
      ) : !problem ? (
        <p role="status" className="text-sm text-zinc-500 dark:text-zinc-400">Ładowanie zadania…</p>
      ) : (
        <div className="rounded-xl border border-zinc-200 bg-white dark:border-zinc-800 dark:bg-zinc-950">
          <ProblemStatement problem={problem} />
        </div>
      )}
    </section>
  );
}
