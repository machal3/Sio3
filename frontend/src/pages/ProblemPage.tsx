import { Code2 } from "lucide-react";
import { BackLink } from "../components/BackLink";
import { useEffect } from "react";
import { Link, useParams } from "react-router-dom";
import { ProblemProgressBadge } from "../components/ProblemProgressBadge";
import { ProblemStatement } from "../components/ProblemStatement";
import { solutionPath } from "../navigation";
import { readProgressMap, setLastProblemId } from "../storage";
import type { Group } from "../types";
import { useProblemDetail } from "../useProblemDetail";

export function ProblemPage({
  group,
  admin = false,
}: {
  group?: Group;
  admin?: boolean;
}) {
  const { id } = useParams();
  const problemId = Number(id);
  const { problem, error } = useProblemDetail(problemId);
  const listPath = group ? `/groups/${encodeURIComponent(group.slug)}` : "/problems";

  useEffect(() => {
    if (problem) {
      setLastProblemId(problem.id, group?.slug);
    }
  }, [problem, group?.slug]);

  const progressState = problem
    ? readProgressMap()[String(problem.id)]?.state ?? null
    : null;

  return (
    <section className="mx-auto flex w-full max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6">
      <nav
        aria-label="Nawigacja zadania"
        className="flex flex-wrap items-center justify-between gap-3"
      >
        <BackLink to={listPath} />

        {problem && !admin && (
          <div className="flex items-center gap-2.5">
            <ProblemProgressBadge state={progressState} />
            <Link
              className="btn-primary"
              to={solutionPath(group?.slug, problem.id)}
            >
              <Code2 aria-hidden="true" className="size-3.5" />
              <span>Rozwiąż</span>
            </Link>
          </div>
        )}
      </nav>

      {error ? (
        <p
          role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 p-4 text-sm text-red-800 dark:border-red-400/30 dark:text-red-300"
        >
          {error}
        </p>
      ) : !problem ? (
        <p role="status" className="py-8 text-sm text-ink-muted">
          Ładowanie treści zadania…
        </p>
      ) : (
        <div className="sheet">
          <ProblemStatement
            problem={problem}
            groupLanguages={group?.allowed_languages}
          />
        </div>
      )}
    </section>
  );
}
