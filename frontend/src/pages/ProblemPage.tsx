import { ListChecks, Pencil, Send } from "lucide-react";
import { BackLink } from "../components/BackLink";
import { useEffect } from "react";
import { Link, useParams } from "react-router-dom";
import { ProblemProgressBadge } from "../components/ProblemProgressBadge";
import { ProblemStatement } from "../components/ProblemStatement";
import { solutionPath } from "../navigation";
import { readProgressMap, setLastProblemId } from "../storage";
import { scoreBadgeMeta } from "../scoreBadge";
import type { CurrentUser, GroupDetail } from "../types";
import { useProblemDetail } from "../useProblemDetail";

export function ProblemPage({
  group,
  admin = false,
  user = null,
}: {
  group?: GroupDetail;
  admin?: boolean;
  user?: CurrentUser | null;
}) {
  const { id } = useParams();
  const problemId = Number(id);
  const { problem, error } = useProblemDetail(problemId);
  const listPath = group
    ? `/groups/${encodeURIComponent(group.slug)}`
    : admin
    ? "/bank"
    : "/problems";

  useEffect(() => {
    if (problem) {
      setLastProblemId(problem.id, group?.slug);
    }
  }, [problem, group?.slug]);

  const progressState = problem
    ? readProgressMap()[String(problem.id)]?.state ?? null
    : null;
  const bestScore = group?.problems.find((p) => p.id === problemId)?.user_best_score;
  const scoreMeta = scoreBadgeMeta(bestScore, problem?.max_points, {
    titlePrefix: "Najlepszy wynik",
  });

  return (
    <section className="mx-auto flex w-full max-w-6xl flex-col gap-4 px-4 py-6 sm:px-6">
      <nav
        aria-label="Nawigacja zadania"
        className="flex flex-wrap items-center justify-between gap-3"
      >
        <BackLink to={listPath} />

        {problem && !admin && (
          <div className="flex items-center gap-2.5">
            {!group ? (
              <ProblemProgressBadge state={progressState} />
            ) : bestScore != null && (
              <span
                title={scoreMeta.title}
                className={`inline-flex h-[2.125rem] min-w-11 items-center justify-center rounded-md border px-2 font-mono text-xs font-semibold tabular-nums leading-none ${scoreMeta.classes}`}
              >
                {scoreMeta.label}
              </span>
            )}
            <Link
              className="btn-primary"
              to={solutionPath(group?.slug, problem.id)}
              state={{ fromStatement: true }}
            >
              <Send aria-hidden="true" className="size-3.5" />
              <span>Wyślij</span>
            </Link>
          </div>
        )}

        {problem &&
          admin &&
          user &&
          (user.is_admin || problem.owner_id === user.id) && (
            <div className="flex flex-wrap items-center gap-2">
              <Link
                className="btn-secondary !h-8 !text-xs"
                to={
                  group
                    ? `/groups/${encodeURIComponent(group.slug)}/problems/${problem.id}/edit`
                    : `/bank/problems/${problem.id}/edit`
                }
              >
                <Pencil className="size-3.5 text-ink-muted" />
                <span>Edytuj treść i limity</span>
              </Link>
              <Link
                className="btn-secondary !h-8 !text-xs"
                to={
                  group
                    ? `/groups/${encodeURIComponent(group.slug)}/problems/${problem.id}/tests`
                    : `/bank/problems/${problem.id}/tests`
                }
              >
                <ListChecks className="size-3.5 text-ink-muted" />
                <span>Testy i grupy</span>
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
