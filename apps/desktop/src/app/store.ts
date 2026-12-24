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

export type TaskListTab = "active" | "attention" | "done" | "all";
export type SessionListTab = "active" | "attention" | "all";
export type ThemeChoice = "system" | "dark" | "light";

interface AppState {
  route: Route;
  history: Route[];
  paletteOpen: boolean;
  theme: ThemeChoice;
  navigate: (route: Route) => void;
  back: () => void;
  setPaletteOpen: (open: boolean) => void;
  setTheme: (theme: ThemeChoice) => void;
}

const THEME_KEY = "aaop.theme";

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
  paletteOpen: false,
  theme: storedTheme(),
  navigate: (route) =>
    set((state) => ({
      route,
      history: [...state.history.slice(-30), state.route],
      paletteOpen: false,
    })),
  back: () =>
    set((state) => {
      const previous = state.history[state.history.length - 1];
      return previous ? { route: previous, history: state.history.slice(0, -1) } : state;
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
