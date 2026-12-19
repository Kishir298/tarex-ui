import { StateEffect, StateField } from "@codemirror/state";
import { type EditorView, type Panel, showPanel } from "@codemirror/view";

export type LocationItem = {
  uri: string;
  /** 0-based */
  line: number;
  character: number;
  label: string;
};

type PanelSpec = {
  title: string;
  items: LocationItem[];
  onPick: (item: LocationItem) => void;
  /** Shows a text query box above the list. */
  query?: boolean;
  /** Optional backing query. Without it, items are filtered by label. */
  onQuery?: (query: string) => LocationItem[] | Promise<LocationItem[]>;
};

export const setLocationList = StateEffect.define<PanelSpec | null>();

const locationsField = StateField.define<PanelSpec | null>({
  create: () => null,
  update(value, tr) {
    for (const e of tr.effects) {
      if (e.is(setLocationList)) return e.value;
    }
    return value;
  },
  provide: (f) =>
    showPanel.from(f, (spec) =>
      spec ? (view) => createPanel(view, spec) : null,
    ),
});

export function openLocationsPanel(view: EditorView, spec: PanelSpec): void {
  view.dispatch({ effects: setLocationList.of(spec) });
}

function closePanel(view: EditorView): void {
  view.dispatch({ effects: setLocationList.of(null) });
  view.focus();
}

function createPanel(view: EditorView, spec: PanelSpec): Panel {
  const dom = document.createElement("div");
  dom.className = "cm-lsp-locations";

  const header = document.createElement("div");
  header.className = "cm-lsp-locations-header";
  dom.appendChild(header);

  let items = spec.items.slice();
  let active = 0;
  let rows: HTMLElement[] = [];
  let querySeq = 0;

  const headerText = () => {
    header.textContent = `${spec.title} (${items.length})`;
  };

  const pick = (i: number) => {
    const item = items[i];
    if (!item) return;
    closePanel(view);
    spec.onPick(item);
  };

  const renderActive = () => {
    rows.forEach((row, index) => {
      row.classList.toggle("cm-lsp-locations-active", index === active);
    });
    rows[active]?.scrollIntoView({ block: "nearest" });
  };

  const list = document.createElement("ul");
  list.tabIndex = 0;
  dom.appendChild(list);

  const renderRows = () => {
    list.textContent = "";
    rows = items.map((item, i) => {
      const li = document.createElement("li");
      li.textContent = item.label;
      li.addEventListener("mousedown", (e) => {
        e.preventDefault();
        pick(i);
      });
      list.appendChild(li);
      return li;
    });
    active = Math.min(active, Math.max(0, items.length - 1));
    headerText();
    renderActive();
  };

  const applyQuery = async (query: string) => {
    const seq = ++querySeq;
    if (!spec.onQuery) {
      const needle = query.trim().toLowerCase();
      items = needle
        ? spec.items.filter((item) => item.label.toLowerCase().includes(needle))
        : spec.items.slice();
      active = 0;
      renderRows();
      return;
    }
    try {
      const found = spec.onQuery(query);
      const result = found instanceof Promise ? await found : found;
      if (seq !== querySeq) return;
      items = result;
      active = 0;
      renderRows();
    } catch {
      // Keep the current list if the query fails.
    }
  };

  let input: HTMLInputElement | null = null;
  if (spec.query) {
    input = document.createElement("input");
    input.type = "text";
    input.className = "cm-lsp-locations-query";
    input.placeholder = "Search...";
    input.setAttribute("aria-label", `${spec.title} search`);
    let timer: number | null = null;
    input.addEventListener("input", () => {
      if (timer !== null) window.clearTimeout(timer);
      const value = input?.value ?? "";
      timer = window.setTimeout(() => void applyQuery(value), 120);
    });
    input.addEventListener("keydown", (e) => {
      if (e.key === "Enter") {
        e.preventDefault();
        pick(active);
      } else if (e.key === "Escape") {
        e.preventDefault();
        closePanel(view);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        list.focus();
      }
    });
    dom.insertBefore(input, list);
  }

  list.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") {
      active = Math.min(active + 1, items.length - 1);
      renderActive();
    } else if (e.key === "ArrowUp") {
      active = Math.max(active - 1, 0);
      renderActive();
    } else if (e.key === "Enter") {
      pick(active);
    } else if (e.key === "Escape") {
      closePanel(view);
    } else {
      return;
    }
    e.preventDefault();
  });

  renderRows();
  return {
    dom,
    mount: () => (input ? input.focus() : list.focus()),
  };
}

export const locationsPanel = locationsField;
