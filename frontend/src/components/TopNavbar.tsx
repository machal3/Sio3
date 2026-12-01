import { AccountAccess } from "./AccountAccess";
import { AlertTriangle, BookOpen, ChevronDown, Moon, Sun } from "lucide-react";
import { Link, matchPath, NavLink, useLocation, useNavigate } from "react-router-dom";
import type { ThemeMode } from "../storage";
import type { CurrentUser, GroupSummary, HealthResponse } from "../types";

interface TopNavbarProps {
  groups: GroupSummary[];
  tasksPath?: string;
  submitPath: string;
  submissionsPath: string;
  admin: boolean;
  user: CurrentUser | null;
  onUserChange: (user: CurrentUser | null) => void;
  health: HealthResponse | null;
  healthError: boolean;
  theme: ThemeMode;
  onToggleTheme: () => void;
}

function navItemClass(active: boolean) {
  return `relative flex h-full flex-1 items-center justify-center px-3.5 text-[13px] font-medium transition-colors sm:flex-none ${
    active
      ? "text-ink after:absolute after:inset-x-2.5 after:bottom-0 after:h-[2px] after:bg-ink"
      : "text-ink-muted hover:text-ink"
  }`;
}

export function TopNavbar({
  admin,
  groups,
  tasksPath,
  submitPath,
  submissionsPath,
  user,
  onUserChange,
  health,
  healthError,
  theme,
  onToggleTheme,
}: TopNavbarProps) {
  const { pathname } = useLocation();
  const navigate = useNavigate();

  const isEditor = Boolean(
    matchPath("/groups/:slug/problems/:id/submit", pathname) ||
      matchPath("/problems/:id/submit", pathname)
  );
  const isSubmitIndex = Boolean(matchPath(submitPath, pathname));
  const isSubmissionsActive =
    pathname.startsWith("/submissions") ||
    Boolean(matchPath("/groups/:slug/submissions", pathname));
  const isRankingActive = Boolean(matchPath("/groups/:slug/ranking", pathname));
  const isMembersActive = Boolean(matchPath("/groups/:slug/members", pathname));
  const isSettingsActive = Boolean(
    matchPath("/groups/:slug/settings", pathname)
  );
  const isUsersActive = pathname === "/users";
  const isBankActive = pathname === "/bank" || pathname.startsWith("/bank/");
  // Ćwiczeniowiec zarządza tylko własnymi grupami, admin wszystkimi.
  const activeGroup = groups.find(
    (g) => `/groups/${encodeURIComponent(g.slug)}` === tasksPath
  );
  const canManageGroup =
    !!user && (user.is_admin || activeGroup?.owner_id === user.id);
  const isNewGroup = pathname === "/new-group";
  const isTasksActive =
    !isEditor &&
    !isSubmitIndex &&
    !isSubmissionsActive &&
    !isRankingActive &&
    !isMembersActive &&
    !isSettingsActive &&
    !isUsersActive &&
    !isNewGroup &&
    !isBankActive;

  const groupValue = isNewGroup ? pathname : tasksPath ?? "";
  const groupLabel =
    groupValue === "/new-group"
      ? "Nowa grupa"
      : groups.find(
          (group) => `/groups/${encodeURIComponent(group.slug)}` === groupValue
        )?.name;

  const isDegraded = !healthError && health !== null && health.status !== "ok";
  const showHealthAlert = healthError || isDegraded;

  return (
    <header className="sticky top-0 z-40 border-b border-line bg-surface/92 backdrop-blur-md">
      <div className="mx-auto grid w-full max-w-6xl grid-cols-[auto_minmax(0,1fr)_auto] grid-rows-[3rem_2.25rem] items-center gap-x-2 px-4 sm:flex sm:h-13 sm:gap-3 sm:px-6">
        <div className="flex min-w-0 items-center gap-2">
          <Link
            to="/"
            className="group flex shrink-0 items-center gap-2 text-ink transition-opacity hover:opacity-85"
          >
            <svg
              aria-hidden="true"
              viewBox="0 0 24 24"
              className="size-5 shrink-0 text-ink"
              fill="none"
            >
              <rect
                x="2"
                y="2"
                width="20"
                height="20"
                rx="3"
                stroke="currentColor"
                strokeWidth="1.75"
              />
              <path
                d="M7.5 8.5L11 12L7.5 15.5M12.5 15.5H16.5"
                stroke="currentColor"
                strokeWidth="1.75"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            <span className="text-sm font-semibold tracking-tight">
              Sio3
            </span>
          </Link>

          <span
            aria-hidden="true"
            className="select-none text-line-strong font-light text-base"
          >
            /
          </span>
        </div>

        <div className="relative min-w-0 max-w-56">
          <select
            aria-label="Wybierz grupę"
            title={groupLabel}
            className="block h-8 w-full cursor-pointer appearance-none truncate rounded-md border border-transparent bg-subtle/75 pl-2.5 pr-7 text-[13px] font-medium text-ink transition-colors hover:border-line hover:bg-subtle focus-visible:border-accent focus-visible:outline-none"
            value={groupValue}
            onChange={(event) => {
              const next = event.target.value;
              if (next.startsWith("/groups/")) {
                if (isRankingActive) {
                  navigate(`${next}/ranking`);
                  return;
                }
                if (isMembersActive) {
                  navigate(`${next}/members`);
                  return;
                }
                if (isSettingsActive) {
                  navigate(`${next}/settings`);
                  return;
                }
                if (!admin && (isEditor || isSubmitIndex)) {
                  navigate(`${next}/submit`);
                  return;
                }
                if (!admin && isSubmissionsActive) {
                  navigate(`${next}/submissions`);
                  return;
                }
              }
              navigate(next);
            }}
          >
            <option value="" disabled>
              Wybierz grupę
            </option>
            {groups.map((group) => (
              <option
                key={group.id}
                value={`/groups/${encodeURIComponent(group.slug)}`}
              >
                {group.name}
              </option>
            ))}
            {admin && <option value="/new-group">+ Nowa grupa…</option>}
          </select>
          <ChevronDown
            aria-hidden="true"
            className="pointer-events-none absolute right-2 top-1/2 size-3.5 -translate-y-1/2 text-ink-muted"
          />
        </div>

        <nav
          className="col-span-3 row-start-2 flex h-full items-center overflow-x-auto border-t border-line sm:ml-2 sm:border-0"
          aria-label="Główna nawigacja"
        >
          <NavLink
            to={tasksPath ?? "/problems"}
            end
            className={() => navItemClass(isTasksActive)}
          >
            Zadania
          </NavLink>
          {tasksPath && (
            <NavLink to={`${tasksPath}/ranking`} className={({ isActive }) => navItemClass(isActive)}>
              Ranking
            </NavLink>
          )}
          {admin ? (
            <>
              {tasksPath && canManageGroup && (
                <>
                  <Link
                    to={`${tasksPath}/members`}
                    aria-current={isMembersActive ? "page" : undefined}
                    className={navItemClass(isMembersActive)}
                  >
                    Członkowie
                  </Link>
                  <Link
                    to={`${tasksPath}/settings`}
                    aria-current={isSettingsActive ? "page" : undefined}
                    className={navItemClass(isSettingsActive)}
                  >
                    Ustawienia
                  </Link>
                </>
              )}
              {user?.is_admin && (
                <Link
                  to="/users"
                  aria-current={isUsersActive ? "page" : undefined}
                  className={navItemClass(isUsersActive)}
                >
                  Użytkownicy
                </Link>
              )}
            </>
          ) : (
            <>
              <NavLink
                to={submitPath}
                end
                className={({ isActive }) => navItemClass(isActive || isEditor)}
              >
                Wyślij
              </NavLink>
              <Link
                to={submissionsPath}
                aria-current={isSubmissionsActive ? "page" : undefined}
                className={navItemClass(isSubmissionsActive)}
              >
                Zgłoszenia
              </Link>
            </>
          )}
        </nav>

        <div className="col-start-3 row-start-1 ml-auto flex shrink-0 items-center gap-1.5">
          {showHealthAlert && (
            <div
              className="inline-flex items-center gap-1.5 rounded border border-amber-700/30 bg-amber-500/10 px-2 py-1 text-[11px] font-medium text-amber-900 dark:border-amber-400/30 dark:text-amber-300"
              title={
                health
                  ? `PostgreSQL: ${health.checks.postgres}, Redis: ${health.checks.redis}`
                  : "Brak połączenia z serwerem"
              }
            >
              <AlertTriangle className="size-3.5 shrink-0" />
              <span className="hidden md:inline">
                {healthError ? "Brak połączenia" : "Ograniczona dostępność"}
              </span>
            </div>
          )}

          {admin && (
            <Link
              to="/bank"
              aria-current={isBankActive ? "page" : undefined}
              title="Baza zadań — Twoje zadania prywatne i wspólna baza publiczna"
              className={`inline-flex h-8 shrink-0 items-center gap-1.5 rounded-md border px-2.5 text-xs font-medium transition-colors ${
                isBankActive
                  ? "border-ink bg-ink text-canvas"
                  : "border-line bg-surface text-ink hover:border-line-strong hover:bg-subtle"
              }`}
            >
              <BookOpen className="size-3.5 shrink-0" />
              <span>
                Baza<span className="hidden sm:inline"> zadań</span>
              </span>
            </Link>
          )}

          <AccountAccess user={user} onChange={onUserChange} />

          <button
            type="button"
            onClick={onToggleTheme}
            title={theme === "dark" ? "Przełącz na jasny motyw" : "Przełącz na ciemny motyw"}
            aria-label="Przełącz motyw jasny/ciemny"
            className="inline-flex size-8 cursor-pointer items-center justify-center rounded-md text-ink-muted transition-colors hover:bg-subtle hover:text-ink"
          >
            {theme === "dark" ? (
              <Sun className="size-4" />
            ) : (
              <Moon className="size-4" />
            )}
          </button>
        </div>
      </div>
    </header>
  );
}
