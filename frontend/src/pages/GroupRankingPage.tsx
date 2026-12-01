import { EyeOff, RefreshCw } from "lucide-react";
import { useEffect, useState, type CSSProperties } from "react";
import { Link } from "react-router-dom";
import {
  fetchGroupRanking,
  peekGroupRanking,
  saveRankingPreferences,
  type GroupRanking,
  type RankingPreferences,
} from "../api";
import { problemPath } from "../navigation";
import { scoreBadgeMeta } from "../scoreBadge";
import type { GroupDetail } from "../types";
import "./GroupRankingPage.css";

const formatPoints = new Intl.NumberFormat("pl-PL");

export function GroupRankingPage({ group }: { group: GroupDetail }) {
  const [category, setCategory] = useState("");
  const [revision, setRevision] = useState(0);
  const [ranking, setRanking] = useState<GroupRanking | null>(() => peekGroupRanking(group.slug, "") ?? null);
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const problems = group.problems.filter(
    problem => !category || String(problem.category_id) === category
  );
  const preferences = ranking?.preferences;

  useEffect(() => {
    const controller = new AbortController();
    fetchGroupRanking(group.slug, category, controller.signal)
      .then(result => {
        if (!controller.signal.aborted) setRanking(result);
      })
      .catch(err => {
        if (!controller.signal.aborted) setError(err.message);
      });
    return () => controller.abort();
  }, [group.slug, category, revision]);

  function reload() {
    setRanking(null);
    setError("");
    setRevision(value => value + 1);
  }

  async function save(nextPreferences: RankingPreferences) {
    setSaving(true);
    setError("");
    try {
      await saveRankingPreferences(group.slug, nextPreferences);
      reload();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Nie udało się zapisać ustawień.");
    } finally {
      setSaving(false);
    }
  }

  const maxTotal = problems.reduce((sum, problem) => sum + problem.max_points, 0);

  return (
    <section className="mx-auto w-full min-w-0 max-w-6xl space-y-4 px-4 py-6 sm:px-6">
      <header className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-xl font-semibold tracking-tight text-ink sm:text-2xl">Ranking</h1>
        <button type="button" onClick={reload} disabled={!ranking && !error}
          className="btn-secondary !h-8 !px-2.5 !text-xs">
          <RefreshCw aria-hidden="true" className={`size-3.5 text-ink-muted ${!ranking && !error ? "animate-spin" : ""}`} />
          <span className="hidden sm:inline">Odśwież</span>
        </button>
      </header>

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div role="group" aria-label="Kategoria"
          className="flex max-w-full overflow-x-auto rounded-md border border-line bg-subtle/70 p-0.5 text-xs">
          {[{ id: "", name: "Ogólne" }, ...group.categories.map(item => ({ id: String(item.id), name: item.name }))].map(item => (
            <button key={item.id} type="button" disabled={saving} aria-pressed={category === item.id}
              onClick={() => {
                if (category === item.id) return;
                setRanking(null);
                setError("");
                setCategory(item.id);
              }}
              className={`shrink-0 cursor-pointer whitespace-nowrap rounded px-2.5 py-1 font-medium transition-colors ${
                category === item.id ? "bg-surface text-ink shadow-2xs" : "text-ink-muted hover:text-ink"}`}>
              {item.name}
            </button>
          ))}
        </div>
        {preferences && (
          <fieldset className="flex min-w-0 flex-wrap items-center gap-x-4 gap-y-1.5 text-xs text-ink-soft" disabled={saving}>
            <legend className="sr-only">Moja widoczność w rankingu</legend>
            <EyeOff aria-hidden="true" className="size-3.5 text-ink-muted" />
            <label className="flex cursor-pointer items-center gap-1.5">
              <input type="checkbox" className="size-3.5 accent-accent" checked={preferences.hide_username}
                onChange={event => void save({ ...preferences, hide_username: event.target.checked })} />
              Ukryj mój nick
            </label>
            <label className="flex cursor-pointer items-center gap-1.5">
              <input type="checkbox" className="size-3.5 accent-accent" checked={preferences.hide_points}
                onChange={event => void save({ ...preferences, hide_points: event.target.checked })} />
              Ukryj moje punkty
            </label>
          </fieldset>
        )}
      </div>

      {error && (
        <div role="alert"
          className="rounded-md border border-red-700/30 bg-red-600/10 px-4 py-3 text-xs text-red-800 dark:border-red-400/30 dark:text-red-300">
          {error}
        </div>
      )}

      {!ranking ? (
        !error && <div role="status" className="sheet px-4 py-10 text-center text-sm text-ink-muted">Ładowanie…</div>
      ) : ranking.entries.length === 0 ? (
        <div className="sheet px-4 py-10 text-center text-sm text-ink-muted">
          W tej grupie nie ma jeszcze uczestników rankingu.
        </div>
      ) : (
        <div className="sheet overflow-hidden">
          <div role="region" aria-label="Przewijana tabela rankingu" tabIndex={0}
            className="group-ranking-viewport max-h-[min(65dvh,44rem)] overflow-auto focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent">
            <table aria-label="Punkty uczestników za zadania" className="group-ranking-table text-sm tabular-nums"
              style={{ "--ranking-task-count": problems.length } as CSSProperties}>
              <colgroup>
                <col className="ranking-place-col" />
                <col className="ranking-nick-col" />
                <col className="ranking-total-col" />
                {problems.map(problem => <col key={problem.id} />)}
              </colgroup>
              <thead className="text-[11px] text-ink-muted">
                <tr>
                  <th scope="col" className="ranking-place font-semibold uppercase tracking-wider">#</th>
                  <th scope="col" className="ranking-nick text-left font-semibold uppercase tracking-wider">Nick</th>
                  <th scope="col" className="ranking-total font-semibold uppercase tracking-wider">Suma</th>
                  {problems.map(problem => (
                    <th scope="col" key={problem.id} className="font-normal">
                      <Link to={problemPath(problem.id, group.slug)} title={problem.title}
                        className="line-clamp-2 wrap-anywhere text-xs font-medium text-ink transition-colors hover:text-accent">
                        {problem.title}
                      </Link>
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {ranking.entries.map((entry, index) => {
                  const totalMeta = scoreBadgeMeta(entry.total, maxTotal);
                  return (
                    <tr key={index}>
                      <td className="ranking-place">
                        <span className={`inline-flex size-6 items-center justify-center rounded-full font-mono text-xs ${
                          entry.place <= 3 ? `font-semibold ${PODIUM[entry.place - 1]}` : "text-ink-muted"}`}>
                          {entry.place}
                        </span>
                      </td>
                      <th scope="row" title={entry.username ?? undefined} className="ranking-nick text-left font-medium text-ink">
                        <span className={`block truncate ${entry.username ? "" : "font-normal italic text-ink-muted"}`}>
                          {entry.username ?? "ukryty"}
                        </span>
                      </th>
                      <td className="ranking-total">
                        {entry.total === null ? (
                          <span className="text-ink-muted">—</span>
                        ) : (
                          <span title={totalMeta.title}
                            className={`inline-flex h-7 min-w-12 items-center justify-center rounded-md border px-2 font-mono text-xs font-semibold leading-none ${totalMeta.classes}`}>
                            {formatPoints.format(entry.total)}
                          </span>
                        )}
                      </td>
                      {problems.map(problem => {
                        const score = entry.scores === null ? null : entry.scores[problem.id] ?? 0;
                        if (!score) {
                          return <td key={problem.id} className="font-mono text-xs text-ink-muted/70">{score === null ? "—" : "0"}</td>;
                        }
                        const meta = scoreBadgeMeta(score, problem.max_points);
                        return (
                          <td key={problem.id}>
                            <span title={meta.title}
                              className={`inline-flex h-6 min-w-10 items-center justify-center rounded border px-1.5 font-mono text-xs font-medium leading-none ${meta.classes}`}>
                              {formatPoints.format(score)}
                            </span>
                          </td>
                        );
                      })}
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
          <p className="flex flex-wrap justify-between gap-x-4 gap-y-1 border-t border-line bg-code-bg px-4 py-2 text-[11px] text-ink-muted">
            <span className="tabular-nums">{ranking.entries.length} os. · {problems.length} zadań</span>
            <span>Liczy się najlepszy wynik w każdym zadaniu. Remis daje wspólne miejsce.</span>
          </p>
        </div>
      )}
    </section>
  );
}

/** Złoto, srebro, brąz — subtelne tła w palecie reszty strony. */
const PODIUM = [
  "bg-amber-400/20 text-amber-800 dark:text-amber-300",
  "bg-stone-400/25 text-stone-700 dark:text-stone-300",
  "bg-orange-700/15 text-orange-800 dark:text-orange-300",
];
