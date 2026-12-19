import { Button } from "@/components/ui/button";
import {
  type DragEvent,
  type PointerEvent as ReactPointerEvent,
  useRef,
  useState,
} from "react";
import {
  clampElementPosition,
  createElement,
  type DesignDocument,
  type DesignElement,
  type ElementKind,
  ELEMENT_PALETTE,
} from "./design";

type Props = {
  doc: DesignDocument;
  selectedId: string | null;
  canUndo: boolean;
  canRedo: boolean;
  onSelect: (id: string | null) => void;
  onCommit: (next: DesignDocument) => void;
  onUndo: () => void;
  onRedo: () => void;
};

type DragState = {
  id: string;
  startX: number;
  startY: number;
  originX: number;
  originY: number;
  moved: boolean;
};

const HANDLE = "application/x-tarex-element";

export function GraphicalEditor({
  doc,
  selectedId,
  canUndo,
  canRedo,
  onSelect,
  onCommit,
  onUndo,
  onRedo,
}: Props) {
  const canvasRef = useRef<HTMLDivElement>(null);
  const dragRef = useRef<DragState | null>(null);
  const [liveDoc, setLiveDoc] = useState<DesignDocument | null>(null);
  const activeDoc = liveDoc ?? doc;
  const selected = activeDoc.elements.find((element) => element.id === selectedId) ?? null;

  const addAt = (kind: ElementKind, x: number, y: number) => {
    const element = createElement(kind, x, y);
    const next = { ...activeDoc, elements: [...activeDoc.elements, element] };
    onCommit(next);
    onSelect(element.id);
  };

  const handleDrop = (event: DragEvent<HTMLDivElement>) => {
    event.preventDefault();
    const kind = event.dataTransfer.getData(HANDLE) as ElementKind;
    if (!ELEMENT_PALETTE.some((entry) => entry.kind === kind)) return;
    const rect = canvasRef.current?.getBoundingClientRect();
    if (!rect) return;
    const element = createElement(kind, 0, 0);
    const pos = clampElementPosition(
      element,
      event.clientX - rect.left,
      event.clientY - rect.top,
      activeDoc.width,
      activeDoc.height,
    );
    addAt(kind, pos.x, pos.y);
  };

  const startMove = (
    event: ReactPointerEvent<HTMLDivElement>,
    element: DesignElement,
  ) => {
    event.stopPropagation();
    onSelect(element.id);
    dragRef.current = {
      id: element.id,
      startX: event.clientX,
      startY: event.clientY,
      originX: element.x,
      originY: element.y,
      moved: false,
    };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  };

  const moveElement = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const dx = event.clientX - drag.startX;
    const dy = event.clientY - drag.startY;
    if (!drag.moved && Math.abs(dx) < 2 && Math.abs(dy) < 2) return;
    drag.moved = true;
    setLiveDoc((current) => {
      const base = current ?? doc;
      const element = base.elements.find((item) => item.id === drag.id);
      if (!element) return base;
      const pos = clampElementPosition(
        element,
        drag.originX + dx,
        drag.originY + dy,
        base.width,
        base.height,
      );
      return {
        ...base,
        elements: base.elements.map((item) =>
          item.id === drag.id ? { ...item, x: pos.x, y: pos.y } : item,
        ),
      };
    });
  };

  const endMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    dragRef.current = null;
    if (!drag) return;
    if ((event.currentTarget as HTMLElement).hasPointerCapture(event.pointerId)) {
      (event.currentTarget as HTMLElement).releasePointerCapture(event.pointerId);
    }
    if (drag.moved && liveDoc) {
      onCommit(liveDoc);
    }
    setLiveDoc(null);
  };

  const patchSelected = (patch: Partial<DesignElement>) => {
    if (!selected) return;
    const next = {
      ...activeDoc,
      elements: activeDoc.elements.map((element) =>
        element.id === selected.id ? { ...element, ...patch } : element,
      ),
    };
    onCommit(next);
  };

  const removeSelected = () => {
    if (!selected) return;
    onCommit({
      ...activeDoc,
      elements: activeDoc.elements.filter((element) => element.id !== selected.id),
    });
    onSelect(null);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="secondary" disabled={!canUndo} onClick={onUndo}>
          Undo
        </Button>
        <Button size="sm" variant="secondary" disabled={!canRedo} onClick={onRedo}>
          Redo
        </Button>
        <Button
          size="sm"
          variant="secondary"
          disabled={!selected}
          onClick={removeSelected}
        >
          Delete element
        </Button>
        <span className="text-[11px] text-muted-foreground">
          Drag from the palette or drag elements on the canvas.
        </span>
      </div>

      <div className="flex flex-wrap gap-1.5">
        {ELEMENT_PALETTE.map((entry) => (
          <button
            key={entry.kind}
            type="button"
            draggable
            onDragStart={(event) => {
              event.dataTransfer.setData(HANDLE, entry.kind);
              event.dataTransfer.effectAllowed = "copy";
            }}
            onClick={() => addAt(entry.kind, 40, 40)}
            className="cursor-grab rounded-md border border-border/70 bg-card px-2.5 py-1 text-[11px] text-foreground hover:bg-accent"
          >
            {entry.label}
          </button>
        ))}
      </div>

      <div className="flex min-h-0 flex-1 gap-2">
        <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-border/60 bg-card/50 p-3">
          <div
            ref={canvasRef}
            role="application"
            aria-label="Design canvas"
            onDragOver={(event) => event.preventDefault()}
            onDrop={handleDrop}
            onPointerDown={() => onSelect(null)}
            className="relative mx-auto border border-dashed border-border"
            style={{
              width: activeDoc.width,
              height: activeDoc.height,
              background: activeDoc.background,
            }}
          >
            {activeDoc.elements.map((element) => (
              <div
                key={element.id}
                onPointerDown={(event) => startMove(event, element)}
                onPointerMove={moveElement}
                onPointerUp={endMove}
                onPointerCancel={endMove}
                className={`absolute cursor-move overflow-hidden select-none ${
                  selectedId === element.id
                    ? "outline-2 outline-offset-1 outline-blue-500"
                    : ""
                }`}
                style={{
                  left: element.x,
                  top: element.y,
                  width: element.width,
                  height: element.height,
                  background:
                    element.kind === "image"
                      ? element.background
                      : element.background === "transparent"
                        ? "transparent"
                        : element.background,
                  color: element.color,
                  fontSize: element.fontSize,
                  border:
                    element.kind === "input"
                      ? "1px solid #cbd5e1"
                      : element.kind === "image"
                        ? "1px dashed #9ca3af"
                        : element.kind === "container"
                          ? "1px solid #e5e7eb"
                          : undefined,
                  borderRadius:
                    element.kind === "button" || element.kind === "container" ? 8 : 4,
                  display: "flex",
                  alignItems:
                    element.kind === "button" ||
                    element.kind === "image" ||
                    element.kind === "input"
                      ? "center"
                      : "flex-start",
                  justifyContent:
                    element.align === "left"
                      ? "flex-start"
                      : element.align === "right"
                        ? "flex-end"
                        : "center",
                  padding: element.padding,
                  textAlign: element.align,
                  whiteSpace: "pre-wrap",
                }}
              >
                {element.kind === "image" ? (
                  <span className="flex h-full w-full items-center justify-center">
                    {element.label}
                  </span>
                ) : (
                  element.label
                )}
              </div>
            ))}
          </div>
        </div>

        <div className="w-[220px] shrink-0 space-y-2 rounded-lg border border-border/60 bg-card/50 p-3 text-[11px]">
          <div className="font-medium text-foreground">Properties</div>
          {selected ? (
            <div className="space-y-2">
              <label className="block">
                <span className="text-muted-foreground">Label</span>
                <textarea
                  value={selected.label}
                  onChange={(event) => patchSelected({ label: event.target.value })}
                  rows={2}
                  className="mt-1 w-full resize-none rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                />
              </label>
              <div className="grid grid-cols-2 gap-2">
                <label className="block">
                  <span className="text-muted-foreground">X</span>
                  <input
                    type="number"
                    value={selected.x}
                    onChange={(event) =>
                      patchSelected({ x: Number(event.target.value) || 0 })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Y</span>
                  <input
                    type="number"
                    value={selected.y}
                    onChange={(event) =>
                      patchSelected({ y: Number(event.target.value) || 0 })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Width</span>
                  <input
                    type="number"
                    value={selected.width}
                    onChange={(event) =>
                      patchSelected({
                        width: Math.max(20, Number(event.target.value) || 20),
                      })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Height</span>
                  <input
                    type="number"
                    value={selected.height}
                    onChange={(event) =>
                      patchSelected({
                        height: Math.max(20, Number(event.target.value) || 20),
                      })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Background</span>
                  <input
                    value={selected.background}
                    onChange={(event) => patchSelected({ background: event.target.value })}
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Color</span>
                  <input
                    value={selected.color}
                    onChange={(event) => patchSelected({ color: event.target.value })}
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Font size</span>
                  <input
                    type="number"
                    value={selected.fontSize}
                    onChange={(event) =>
                      patchSelected({
                        fontSize: Math.max(8, Number(event.target.value) || 8),
                      })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Padding</span>
                  <input
                    type="number"
                    min={0}
                    value={selected.padding}
                    onChange={(event) =>
                      patchSelected({
                        padding: Math.max(0, Number(event.target.value) || 0),
                      })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  />
                </label>
                <label className="block">
                  <span className="text-muted-foreground">Alignment</span>
                  <select
                    value={selected.align}
                    onChange={(event) =>
                      patchSelected({
                        align: event.target.value as DesignElement["align"],
                      })
                    }
                    className="mt-1 w-full rounded-md border border-border/70 bg-background px-2 py-1 text-foreground"
                  >
                    <option value="left">Left</option>
                    <option value="center">Center</option>
                    <option value="right">Right</option>
                  </select>
                </label>
              </div>
            </div>
          ) : (
            <p className="text-muted-foreground">
              Select an element to edit its properties.
            </p>
          )}
        </div>
      </div>
    </div>
  );
}
