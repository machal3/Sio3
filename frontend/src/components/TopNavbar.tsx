import { AdminAccess } from "./AdminAccess";
import { ChevronDown, Moon, Sun, UsersRound } from "lucide-react";
import { Link, matchPath, NavLink, useLocation, useNavigate } from "react-router-dom";
import type { ThemeMode } from "../storage";
import type { GroupSummary, HealthResponse } from "../types";

interface TopNavbarProps {
  groups: GroupSummary[];
  tasksPath?: string;
  submitPath: string;
  admin: boolean;
  onAdminChange: (value: boolean) => void;
  health: HealthResponse | null;
  healthError: boolean;
  theme: ThemeMode;
  onToggleTheme: () => void;
}

function tabClass(active: boolean) {
  return `relative flex h-full flex-1 items-center justify-center px-3 text-sm font-medium transition-colors sm:flex-none ${
    active
      ? "text-sky-600 after:absolute after:inset-x-2 after:bottom-0 after:h-0.5 after:rounded-full after:bg-sky-600 dark:text-sky-400"
      : "text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100"
  }`;
}

export function TopNavbar({
  admin,
  groups,
  tasksPath,
  submitPath,
  onAdminChange,
  health,
  healthError,
  theme,
  onToggleTheme,
}: TopNavbarProps) {
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const isEditor = Boolean(
    matchPath("/groups/:slug/problems/:id/submit", pathname) || matchPath("/problems/:id/submit", pathname)
  );
  const isSubmitIndex = Boolean(matchPath(submitPath, pathname));
  const isSubmissionsActive = pathname.startsWith("/submissions");
  const groupValue = pathname === "/new-group" ? pathname : tasksPath ?? "";
  const groupLabel = groupValue === "/new-group"
    ? "Nowa grupa"
    : groups.find(group => `/groups/${encodeURIComponent(group.slug)}` === groupValue)?.name;

  const isOnline = !healthError && health?.status === "ok";
  const isDegraded = !healthError && health !== null && health.status !== "ok";

  return (
    <header className="sticky top-0 z-40 h-24 border-b border-zinc-200 bg-white/95 backdrop-blur-sm sm:h-14 dark:border-zinc-800 dark:bg-zinc-950/95">
      <div className="mx-auto grid h-full w-full grid-cols-[auto_minmax(0,1fr)_auto] grid-rows-[3.25rem_1fr] items-center gap-x-3 px-3 sm:flex sm:gap-4 sm:px-4 lg:px-6">
        <Link
          to="/"
          className="flex items-center gap-2.5 text-zinc-900 transition-opacity hover:opacity-90 dark:text-zinc-100"
        >
          <span className="flex h-7 w-7 items-center justify-center rounded-md bg-sky-600 font-mono text-xs font-bold text-white">
            PW
          </span>
          <span className="hidden text-sm font-semibold tracking-tight sm:inline">PW Judge</span>
        </Link>

        <div className="group relative min-w-0 sm:w-40 lg:w-56">
          <UsersRound
            aria-hidden="true"
            className="pointer-events-none absolute left-2.5 top-1/2 hidden size-4 -translate-y-1/2 text-zinc-500 group-focus-within:text-sky-600 min-[380px]:block dark:text-zinc-400 dark:group-focus-within:text-sky-400"
          />
          <select
            aria-label="Wybierz grupę"
            title={groupLabel}
            className="block h-9 w-full cursor-pointer appearance-none truncate rounded-lg border border-zinc-200 bg-zinc-100/80 pl-2.5 pr-7 text-sm font-medium text-zinc-800 transition-colors hover:border-zinc-300 hover:bg-zinc-200/70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-600 motion-reduce:transition-none min-[380px]:pl-8 dark:scheme-dark dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:border-zinc-700 dark:hover:bg-zinc-800 dark:focus-visible:outline-sky-400"
            value={groupValue}
            onChange={event => {
              const next = event.target.value;
              navigate((isEditor || isSubmitIndex) && next !== "/new-group" ? `${next}/submit` : next);
            }}
          >
            <option value="" disabled>Wybierz grupę</option>
            {groups.map(group => <option key={group.id} value={`/groups/${encodeURIComponent(group.slug)}`}>{group.name}</option>)}
            {admin && <option value="/new-group">+ Nowa grupa</option>}
          </select>
          <ChevronDown
            aria-hidden="true"
            className="pointer-events-none absolute right-2 top-1/2 size-3.5 -translate-y-1/2 text-zinc-500 dark:text-zinc-400"
          />
        </div>

        <nav className="col-span-3 row-start-2 flex h-full items-center border-t border-zinc-200 sm:border-0 dark:border-zinc-800" aria-label="Główna nawigacja">
          <NavLink to={tasksPath ?? "/problems"} end className={({ isActive }) => tabClass(isActive)}>
            Zadania
          </NavLink>
          <NavLink to={isSubmitIndex ? submitPath + search : submitPath} end className={({ isActive }) => tabClass(isActive || isEditor)}>
            Wyślij
          </NavLink>
          <Link to="/submissions" aria-current={isSubmissionsActive ? "true" : undefined} className={tabClass(isSubmissionsActive)}>
            Zgłoszenia
          </Link>
        </nav>

        <div className="col-start-3 row-start-1 ml-auto flex shrink-0 items-center gap-2.5">
          <AdminAccess active={admin} onChange={onAdminChange} />
          <div
            className={`hidden md:inline-flex items-center gap-2 rounded-full border px-2.5 py-1 text-xs font-medium ${
              isOnline
                ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300"
                : isDegraded
                ? "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
                : "border-zinc-300 bg-zinc-100 text-zinc-600 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-400"
            }`}
            title={
              health
                ? `PostgreSQL: ${health.checks.postgres}, Redis: ${health.checks.redis}`
                : "Sprawdzanie statusu usługi..."
            }
          >
            <span
              className={`h-2 w-2 rounded-full ${
                isOnline
                  ? "bg-emerald-500"
                  : isDegraded
                  ? "bg-amber-500 animate-pulse"
                  : healthError
                  ? "bg-red-500"
                  : "bg-zinc-400"
              }`}
            />
            <span>
              {isOnline
                ? "Judge Online"
                : isDegraded
                ? "Judge Degraded"
                : healthError
                ? "Judge Offline"
                : "Łączenie..."}
            </span>
          </div>

          <button
            type="button"
            onClick={onToggleTheme}
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-200 bg-zinc-100/80 px-2.5 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-200/70 dark:border-zinc-800 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800 cursor-pointer transition-colors"
            aria-label="Przełącz motyw jasny/ciemny"
          >
            {theme === "dark" ? (
              <>
                <Sun className="h-3.5 w-3.5 text-amber-400" />
                <span className="hidden sm:inline">Jasny</span>
              </>
            ) : (
              <>
                <Moon className="h-3.5 w-3.5 text-zinc-600" />
                <span className="hidden sm:inline">Ciemny</span>
              </>
            )}
          </button>
        </div>
      </div>
    </header>
  );
}
