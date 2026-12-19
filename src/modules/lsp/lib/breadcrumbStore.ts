import { create } from "zustand";

type State = {
  byPath: Record<string, string[]>;
  set: (path: string, trail: string[]) => void;
};

function sameTrail(a: string[], b: string[]): boolean {
  return a.length === b.length && a.every((value, index) => value === b[index]);
}

/** Last symbol trail each open editor reported from its language server. */
export const useBreadcrumbStore = create<State>((set) => ({
  byPath: {},
  set: (path, trail) =>
    set((state) => {
      const previous = state.byPath[path] ?? [];
      if (sameTrail(previous, trail)) return state;
      const byPath = { ...state.byPath };
      if (trail.length > 0) byPath[path] = trail;
      else delete byPath[path];
      return { byPath };
    }),
}));
