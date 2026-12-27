import { create } from "zustand";

/** Screens of the app. Approvals (M4) and later sections are added with their milestones. */
export type Route =
  | { name: "overview" }
  | { name: "approvals" }
  | { name: "tasks"; taskId?: string; tab?: TaskListTab }
  | { name: "task-new"; projectId?: string }
  | { name: "plans"; planId?: string; view?: "settings" | undefined }
  | { name: "sessions"; sessionId?: string; tab?: SessionListTab }
  | { name: "activity" }
  | { name: "projects"; projectId?: string; view?: "settings" | undefined }
  | { name: "settings" };

/** A sidebar section: every screen belongs to one; New task belongs to Tasks. */
export type Section = Exclude<Route["name"], "task-new">;

export function sectionOf(route: Route): Section {
  return route.name === "task-new" ? "tasks" : route.name;
}

export type TaskListTab = "active" | "attention" | "done" | "all";
export type SessionListTab = "active" | "attention" | "all";
export type ThemeChoice = "system" | "dark" | "light";

interface AppState {
  route: Route;
  history: Route[];
  /** The last screen shown in each section, to come back to it from the sidebar. */
  lastBySection: Partial<Record<Section, Route>>;
  paletteOpen: boolean;
  theme: ThemeChoice;
  navigate: (route: Route) => void;
  /** Open a section where it was left; from inside it, go to its first screen. */
  openSection: (section: Section) => void;
  back: () => void;
  setPaletteOpen: (open: boolean) => void;
  setTheme: (theme: ThemeChoice) => void;
}

const THEME_KEY = "aaop.theme";

/** New task is a form to fill once, not a place to come back to. */
function remember(
  last: Partial<Record<Section, Route>>,
  route: Route,
): Partial<Record<Section, Route>> {
  return route.name === "task-new" ? last : { ...last, [sectionOf(route)]: route };
}

function storedTheme(): ThemeChoice {
  try {
    const value = globalThis.localStorage?.getItem(THEME_KEY);
    return value === "dark" || value === "light" ? value : "system";
  } catch {
    return "system";
  }
}

export const useApp = create<AppState>((set) => ({
  route: { name: "overview" },
  history: [],
  lastBySection: {},
  paletteOpen: false,
  theme: storedTheme(),
  navigate: (route) =>
    set((state) => ({
      route,
      history: [...state.history.slice(-30), state.route],
      lastBySection: remember(state.lastBySection, route),
      paletteOpen: false,
    })),
  openSection: (section) => {
    const { route, lastBySection, navigate } = useApp.getState();
    const here = sectionOf(route) === section;
    navigate(
      here
        ? ({ name: section } as Route)
        : (lastBySection[section] ?? ({ name: section } as Route)),
    );
  },
  back: () =>
    set((state) => {
      const previous = state.history[state.history.length - 1];
      return previous
        ? {
            route: previous,
            history: state.history.slice(0, -1),
            lastBySection: remember(state.lastBySection, previous),
          }
        : state;
    }),
  setPaletteOpen: (paletteOpen) => set({ paletteOpen }),
  setTheme: (theme) => {
    try {
      globalThis.localStorage?.setItem(THEME_KEY, theme);
    } catch {
      // Storage unavailable: the choice lasts for this window only.
    }
    set({ theme });
  },
}));
