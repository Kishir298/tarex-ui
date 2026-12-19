import { Button } from "@/components/ui/button";
import { redo, undo } from "@codemirror/commands";
import CodeMirror, { type ReactCodeMirrorRef } from "@uiw/react-codemirror";
import { useCallback, useEffect, useRef } from "react";

type Props = {
  path: string | null;
  content: string;
  dirty: boolean;
  saving: boolean;
  onChange: (next: string) => void;
  onSave: () => void;
};

export function CodeWorkspace({
  path,
  content,
  dirty,
  saving,
  onChange,
  onSave,
}: Props) {
  const cmRef = useRef<ReactCodeMirrorRef>(null);

  const runUndo = useCallback(() => {
    const view = cmRef.current?.view;
    if (view) undo(view);
  }, []);

  const runRedo = useCallback(() => {
    const view = cmRef.current?.view;
    if (view) redo(view);
  }, []);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
        event.preventDefault();
        if (path && dirty && !saving) onSave();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [dirty, onSave, path, saving]);

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" variant="secondary" onClick={runUndo} disabled={!path}>
          Undo
        </Button>
        <Button size="sm" variant="secondary" onClick={runRedo} disabled={!path}>
          Redo
        </Button>
        <Button
          size="sm"
          variant="secondary"
          onClick={onSave}
          disabled={!path || !dirty || saving}
        >
          {saving ? "Saving..." : "Save"}
        </Button>
        <span
          className="ml-auto max-w-[45%] truncate font-mono text-[10.5px] text-muted-foreground"
          title={path ?? undefined}
        >
          {path ? path.split(/[\\/]/).slice(-2).join("/") : "No file selected"}
          {dirty ? " (unsaved)" : ""}
        </span>
      </div>
      <div className="min-h-0 flex-1 overflow-auto rounded-lg border border-border/60 bg-background">
        {path ? (
          <CodeMirror
            ref={cmRef}
            value={content}
            height="100%"
            style={{ height: "100%", minHeight: "240px" }}
            onChange={onChange}
            basicSetup={{
              foldGutter: true,
              highlightActiveLine: true,
              autocompletion: true,
            }}
          />
        ) : (
          <div className="flex h-full items-center justify-center p-6 text-[12px] text-muted-foreground">
            Select a file in the codespace to edit it.
          </div>
        )}
      </div>
      <div className="text-[10.5px] text-muted-foreground">
        Changes save automatically and update the graphical editor and preview in real time.
      </div>
    </div>
  );
}
