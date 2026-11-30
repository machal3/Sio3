import { useEffect, useState, type Dispatch, type FormEvent, type SetStateAction } from "react";
import { Link, useParams } from "react-router-dom";
import { createGroupTaskCategory, fetchGroup, rejudgeProblem, updateGroupTask } from "../api";
import { GroupForm } from "../components/GroupForms";
import { ProblemProgressBadge } from "../components/ProblemProgressBadge";
import type { GroupDetail, GroupProblem } from "../types";
import { readProgressMap, type ThemeMode } from "../storage";
import { ProblemPage } from "./ProblemPage";
import { SubmissionPanel } from "./SubmissionPanel";

const layout = "mx-auto max-w-6xl px-4 py-8 sm:px-6 space-y-5";
const control = "rounded-md border border-zinc-300 bg-white px-3 py-2 text-sm dark:border-zinc-700 dark:bg-zinc-900";
const categoryOrder = new Intl.Collator("pl");
const calendarDate = new Intl.DateTimeFormat("sv-SE", { timeZone: "Europe/Warsaw", dateStyle: "short" });
const displayDate = new Intl.DateTimeFormat("pl-PL", { timeZone: "UTC", dateStyle: "medium" });

export function GroupRoute({ admin, theme, submit = false }: { admin: boolean; theme: ThemeMode; submit?: boolean }) {
  const { slug = "", id } = useParams();
  return <GroupPage key={slug} slug={slug} problemId={id} admin={admin} theme={theme} submit={submit} />;
}

function GroupPage({ slug, problemId, admin, theme, submit }: {
  slug: string; problemId?: string; admin: boolean; theme: ThemeMode; submit: boolean;
}) {
  const groupPath = `/groups/${encodeURIComponent(slug)}`;
  const [group, setGroup] = useState<GroupDetail | null>(null);
  const [error, setError] = useState("");
  const [uploading, setUploading] = useState(false);

  useEffect(() => {
    const ctrl = new AbortController();
    fetchGroup(slug, ctrl.signal).then(result => {
      if (ctrl.signal.aborted) return;
      setGroup({ ...result, categories: result.categories.sort((a, b) => categoryOrder.compare(a.name, b.name)) });
      setError("");
    }).catch(err => {
      if (!ctrl.signal.aborted) setError(err.message);
    });
    return () => ctrl.abort();
  }, [slug]);

  if (!group) return <section className={layout}><Link to="/">Grupy</Link>
    <p role="status">{error || "Ładowanie grupy…"}</p></section>;
  if (submit) return <SubmissionPanel group={group} theme={theme} />;

  if (problemId) {
    if (!group.problems.some(p => p.id === Number(problemId))) return <section className={layout}>
      <Link to={groupPath}>{group.name}</Link><p>Brak zadania w tej grupie.</p></section>;
    return <ProblemPage group={group} />;
  }

  return <section className={layout}>
    <header className="flex flex-wrap items-start justify-between gap-3">
      <div>
        <h1 className="text-2xl font-bold tracking-tight">Zadania</h1>
        <p className="text-sm text-zinc-500 dark:text-zinc-400">{group.name}</p>
      </div>
      {admin && <button className="action" onClick={() => setUploading(!uploading)}>
        {uploading ? "Zamknij formularz" : "+ Dodaj zadanie (ZIP)"}
      </button>}
    </header>
    {group.description && <p className="whitespace-pre-line">{group.description}</p>}
    {admin && uploading && <GroupForm kind="problem" groupId={group.id} categories={group.categories} onCreated={problem => {
      setUploading(false);
      setGroup(current => current && {
        ...current,
        problems: [...current.problems, problem],
      });
    }} />}
    <GroupTasks group={group} groupPath={groupPath} admin={admin} onChange={setGroup} />
  </section>;
}

function GroupTasks({ group, groupPath, admin, onChange }: {
  group: GroupDetail; groupPath: string; admin: boolean;
  onChange: Dispatch<SetStateAction<GroupDetail | null>>;
}) {
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("");
  const [view, setView] = useState("categories");
  const [addingCategory, setAddingCategory] = useState(false);
  const [editing, setEditing] = useState<number | null>(null);
  const [pending, setPending] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");

  async function save(change: () => Promise<void>) {
    setPending(true);
    setError("");
    setNotice("");
    try {
      await change();
    } catch (err) {
      setError(err instanceof Error ? err.message : "Operacja się nie powiodła.");
    } finally {
      setPending(false);
    }
  }

  function addCategory(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const name = String(new FormData(event.currentTarget).get("name")).trim();
    void save(async () => {
      const created = await createGroupTaskCategory(group.id, name);
      onChange(current => current && {
        ...current,
        categories: [...current.categories, created].sort((a, b) => categoryOrder.compare(a.name, b.name)),
      });
      setAddingCategory(false);
      setNotice(`Utworzono kategorię „${created.name}”.`);
    });
  }

  function editTask(event: FormEvent<HTMLFormElement>, problem: GroupProblem) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    void save(async () => {
      const organization = await updateGroupTask(group.id, problem.id, {
        category_id: Number(data.get("category")),
        due_date: String(data.get("due_date")) || null,
      });
      onChange(current => current && {
        ...current,
        problems: current.problems.map(item => item.id === problem.id ? { ...item, ...organization } : item),
      });
      setEditing(null);
      setNotice(`Zapisano ustawienia zadania „${problem.title}”.`);
    });
  }

  const progress = readProgressMap();
  const search = query.trim().toLocaleLowerCase("pl");
  const problems = group.problems.filter(problem =>
    (!category || category === String(problem.category_id)) &&
    (problem.title.toLocaleLowerCase("pl").includes(search) ||
      problem.slug.includes(search) || `#${problem.id}`.includes(search))
  );
  const today = calendarDate.format(new Date());
  const byCategory = new Map<number, GroupProblem[]>();
  for (const problem of problems) {
    const tasks = byCategory.get(problem.category_id) ?? [];
    tasks.push(problem);
    byCategory.set(problem.category_id, tasks);
  }
  let sections: { id: string | number; title: string; problems: GroupProblem[] }[] = group.categories
    .map(item => ({ id: item.id, title: item.name, problems: byCategory.get(item.id) ?? [] }));
  if (view === "deadlines") {
    const dated = problems.flatMap(problem => problem.due_date ? [{ problem, date: problem.due_date }] : [])
      .sort((a, b) => a.date.localeCompare(b.date));
    sections = [
      { id: "upcoming", title: "Nadchodzące terminy", problems: dated.filter(item => item.date >= today).map(item => item.problem) },
      { id: "overdue", title: "Po terminie", problems: dated.filter(item => item.date < today).reverse().map(item => item.problem) },
      { id: "undated", title: "Bez terminu", problems: problems.filter(problem => !problem.due_date) },
    ];
  }
  const categoryNames = new Map(group.categories.map(item => [item.id, item.name]));
  const categoryOptions = group.categories.map(item => <option key={item.id} value={item.id}>{item.name}</option>);

  return <>
    <div className="flex flex-wrap items-end gap-3">
      <label className="grid gap-1 text-sm">Szukaj zadania
        <input className={control} type="search" value={query} onChange={event => setQuery(event.target.value)} />
      </label>
      <label className="grid gap-1 text-sm">Kategoria
        <select className={control} value={category} onChange={event => setCategory(event.target.value)}>
          <option value="">Każda kategoria</option>
          {categoryOptions}
        </select>
      </label>
      <label className="grid gap-1 text-sm">Grupowanie
        <select className={control} value={view} onChange={event => setView(event.target.value)}>
          <option value="categories">Według kategorii</option>
          <option value="deadlines">Według terminu</option>
        </select>
      </label>
      {admin && <button className="action sm:ml-auto" disabled={pending} onClick={() => setAddingCategory(!addingCategory)}>
        {addingCategory ? "Zamknij formularz kategorii" : "+ Nowa kategoria"}
      </button>}
    </div>
    {admin && addingCategory && <form className="group-panel admin-form max-w-md" onSubmit={addCategory}>
      <label>Nazwa kategorii<input name="name" required maxLength={100} /></label>
      <button className="action" disabled={pending}>Utwórz kategorię</button>
    </form>}
    {notice && <p role="status">{notice}</p>}
    {error && <p role="alert" className="text-red-700 dark:text-red-300">{error}</p>}
    {problems.length === 0 && <p>{group.problems.length ? "Brak zadań pasujących do filtrów." : "W tej grupie nie ma jeszcze zadań."}</p>}
    {problems.length > 0 && <div className="grid gap-4">
      {sections.filter(section => section.problems.length > 0).map(section => <section key={section.id} className="space-y-2">
        <h2 className="text-lg font-semibold">{section.title}</h2>
        <ul className="group-panel !p-0 divide-y divide-zinc-200 dark:divide-zinc-800">
          {section.problems.map(problem => <li key={problem.id} className="px-5 py-3">
            <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
              <Link className="grow font-medium hover:text-sky-600" to={`${groupPath}/problems/${problem.id}`}>{problem.title}</Link>
              {view === "deadlines" && <span className="text-sm text-zinc-500 dark:text-zinc-400">
                {categoryNames.get(problem.category_id)}
              </span>}
              {problem.due_date && <time dateTime={problem.due_date} className={`text-sm ${
                problem.due_date < today ? "text-amber-700 dark:text-amber-300" : "text-zinc-500 dark:text-zinc-400"
              }`}>
                {problem.due_date < today ? "Po terminie · " : "Termin · "}
                {displayDate.format(new Date(problem.due_date))}
              </time>}
              <span className="text-xs text-zinc-500 dark:text-zinc-400">{problem.max_points} pkt</span>
              <ProblemProgressBadge state={progress[problem.id]?.state ?? null} />
              {admin && <>
                <button className="text-sm underline disabled:opacity-50" disabled={pending}
                  onClick={() => setEditing(editing === problem.id ? null : problem.id)}>
                  {editing === problem.id ? "Zamknij edycję" : "Edytuj kategorię i termin"}
                </button>
                <button className="text-sm underline disabled:opacity-50" disabled={pending}
                  onClick={() => void save(async () => {
                    const result = await rejudgeProblem(problem.id);
                    setNotice(`Liczba zgłoszeń przekazanych do ponownej oceny: ${result.rejudged_count}.`);
                  })}>
                  Oceń ponownie
                </button>
              </>}
            </div>
            {admin && editing === problem.id && <form className="mt-4 flex flex-wrap items-end gap-3" onSubmit={event => editTask(event, problem)}>
              <label className="grid gap-1 text-sm">Kategoria zadania
                <select className={control} name="category" defaultValue={problem.category_id} required>
                  {categoryOptions}
                </select>
              </label>
              <label className="grid gap-1 text-sm">Termin oddania
                <input className={control} name="due_date" type="date" max="9999-12-31" defaultValue={problem.due_date ?? ""} />
              </label>
              <button className="action" disabled={pending}>Zapisz</button>
            </form>}
          </li>)}
        </ul>
      </section>)}
    </div>}
  </>;
}
