import { Button } from "@/components/ui/button";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { CodeWorkspace } from "./CodeWorkspace";
import {
  DESIGN_CODE_FILE,
  codeToDesign,
  commitHistory,
  createHistory,
  type DesignDocument,
  type DesignHistory,
  defaultDesign,
  designToHtml,
  designToReact,
  isHtmlPath,
  parseDesign,
  redoHistory,
  undoHistory,
} from "./design";
import { GraphicalEditor } from "./GraphicalEditor";

type DevStatus = {
  root: string;
  source: string | null;
  exists: boolean;
  windowOpen: boolean;
  generatedFiles: number;
  changedFiles: number;
  hasUndeployedChanges: boolean;
  preserved: string[];
};

type DirEntry = {
  name: string;
  kind: "file" | "dir" | "symlink";
};

const DESIGN_FILE = ".tarex-design.json";
const SKIP_TREE = new Set([
  ".git",
  "node_modules",
  "target",
  "dist",
  "binaries",
  ".secrets",
  "release-assets",
  "dev-release-out",
]);

function joinPath(base: string, child: string): string {
  if (base.endsWith("/") || base.endsWith("\\")) return `${base}${child}`;
  return `${base}/${child}`;
}

function samePath(a: string, b: string): boolean {
  return a.replace(/\\/g, "/") === b.replace(/\\/g, "/");
}

function TreeNode({
  path,
  name,
  kind,
  depth,
  activePath,
  onOpenFile,
}: {
  path: string;
  name: string;
  kind: "file" | "dir" | "symlink";
  depth: number;
  activePath: string | null;
  onOpenFile: (path: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [children, setChildren] = useState<DirEntry[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const entries = await invoke<DirEntry[]>("fs_read_dir", {
        path,
        showHidden: false,
        workspace: null,
      });
      setChildren(
        entries
          .filter((entry) => !SKIP_TREE.has(entry.name))
          .sort((a, b) => {
            if (a.kind !== b.kind) return a.kind === "dir" ? -1 : 1;
            return a.name.localeCompare(b.name);
          }),
      );
      setError(null);
    } catch (cause) {
      setError(String(cause));
    }
  }, [path]);

  const toggle = () => {
    const next = !expanded;
    setExpanded(next);
    if (next && children === null) void load();
  };

  return (
    <div>
      <button
        type="button"
        onClick={() => (kind === "dir" ? toggle() : onOpenFile(path))}
        className={`flex w-full items-center gap-1 truncate rounded px-1.5 py-0.5 text-left text-[11px] hover:bg-accent ${
          activePath === path ? "bg-accent text-foreground" : "text-muted-foreground"
        }`}
        style={{ paddingLeft: 6 + depth * 10 }}
        title={path}
      >
        <span className="w-3 shrink-0 text-[9px]">{kind === "dir" ? (expanded ? "v" : ">") : ""}</span>
        <span className="truncate">{name}</span>
      </button>
      {expanded && error ? (
        <div className="px-2 text-[10px] text-red-400">{error}</div>
      ) : null}
      {expanded && children
        ? children.map((child) => (
            <TreeNode
              key={child.name}
              path={joinPath(path, child.name)}
              name={child.name}
              kind={child.kind}
              depth={depth + 1}
              activePath={activePath}
              onOpenFile={onOpenFile}
            />
          ))
        : null}
    </div>
  );
}

export function DeveloperWorkbench() {
  const [status, setStatus] = useState<DevStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [history, setHistory] = useState<DesignHistory>(() =>
    createHistory(defaultDesign()),
  );
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [designLoaded, setDesignLoaded] = useState(false);
  const [previewMode, setPreviewMode] = useState<"design" | "html">("design");

  const [filePath, setFilePath] = useState<string | null>(null);
  const [fileContent, setFileContent] = useState("");
  const [fileDirty, setFileDirty] = useState(false);
  const [saving, setSaving] = useState(false);
  const fileDirtyRef = useRef(false);
  fileDirtyRef.current = fileDirty;

  const [rootEntries, setRootEntries] = useState<DirEntry[]>([]);
  const [prTitle, setPrTitle] = useState("");
  const [prDescription, setPrDescription] = useState("");
  const [prBase, setPrBase] = useState("main");
  const [prToken, setPrToken] = useState("");
  const [prUrl, setPrUrl] = useState<string | null>(null);
  const [conflicts, setConflicts] = useState<string[]>([]);
  const [closePrompt, setClosePrompt] = useState<"close" | "delete" | null>(null);
  const forceCloseRef = useRef(false);

  const designPath = status ? joinPath(status.root, DESIGN_FILE) : null;
  const designCodePath = status ? joinPath(status.root, DESIGN_CODE_FILE) : null;
  const design = history.present;
  const designRef = useRef(design);
  designRef.current = design;
  const designOriginRef = useRef<"graphical" | "code">("graphical");
  const lastPersistedRef = useRef<DesignDocument | null>(null);
  const lastPersistPathRef = useRef<string | null>(null);
  const filePathRef = useRef<string | null>(null);
  filePathRef.current = filePath;

  const loadStatus = useCallback(async () => {
    try {
      const next = await invoke<DevStatus>("dev_codespace_status");
      setStatus(next);
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  useEffect(() => {
    void loadStatus();
  }, [loadStatus]);

  const startEnvironment = useCallback(async () => {
    setBusy(true);
    setError(null);
    try {
      await invoke<DevStatus>("dev_codespace_start", { source: null });
      await invoke("dev_codespace_open_window");
      await loadStatus();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  }, [loadStatus]);

  // Load the tree and persisted design whenever the codespace root appears.
  useEffect(() => {
    if (!status?.exists) return;
    let cancelled = false;
    const load = async () => {
      try {
        const entries = await invoke<DirEntry[]>("fs_read_dir", {
          path: status.root,
          showHidden: false,
          workspace: null,
        });
        if (cancelled) return;
        setRootEntries(
          entries
            .filter((entry) => !SKIP_TREE.has(entry.name) && entry.name !== DESIGN_FILE)
            .sort((a, b) => {
              if (a.kind !== b.kind) return a.kind === "dir" ? -1 : 1;
              return a.name.localeCompare(b.name);
            }),
        );
      } catch (cause) {
        if (!cancelled) setError(String(cause));
      }
    };
    void load();

    if (designPath && !designLoaded) {
      const loadDesign = async () => {
        try {
          const result = await invoke<{ kind: string; content?: string }>(
            "fs_read_file",
            { path: designPath, workspace: null },
          );
          if (result.kind === "text" && result.content) {
            const parsed = parseDesign(JSON.parse(result.content));
            if (parsed && !cancelled) {
              setHistory(createHistory(parsed));
            }
          }
        } catch {
          // First run: no saved design yet. Keep the default document.
        } finally {
          if (!cancelled) setDesignLoaded(true);
        }
      };
      void loadDesign();
    }
    return () => {
      cancelled = true;
    };
  }, [status?.exists, status?.root, designPath, designLoaded]);

  // Persist the design and its generated React component code as soon as an
  // edit commits. Graph edits regenerate the component file; edits made in
  // the code editor write only the design state so non-visual code survives.
  useEffect(() => {
    if (!designPath || !designLoaded || !status?.exists) return;
    if (lastPersistPathRef.current !== designPath) {
      lastPersistPathRef.current = designPath;
      lastPersistedRef.current = design;
      return;
    }
    if (lastPersistedRef.current === design) return;
    const origin = designOriginRef.current;
    const generated = designToReact(design);
    const timer = window.setTimeout(() => {
      lastPersistedRef.current = design;
      invoke("fs_write_file", {
        path: designPath,
        content: JSON.stringify(design, null, 2),
        workspace: null,
        source: "developer",
      }).catch((cause) => setError(String(cause)));
      if (designCodePath && origin === "graphical") {
        invoke("fs_write_file", {
          path: designCodePath,
          content: generated,
          workspace: null,
          source: "developer",
        })
          .then(() => {
            const open = filePathRef.current;
            if (open && samePath(open, designCodePath)) {
              setFileContent(generated);
              setFileDirty(false);
            }
          })
          .catch((cause) => setError(String(cause)));
      }
    }, 15);
    return () => window.clearTimeout(timer);
  }, [design, designPath, designCodePath, designLoaded, status?.exists]);

  const openFile = useCallback(async (path: string) => {
    try {
      const result = await invoke<{ kind: string; content?: string; size: number }>(
        "fs_read_file",
        { path, workspace: null },
      );
      if (result.kind !== "text") {
        setError("This file is binary or too large to edit here.");
        return;
      }
      setFilePath(path);
      setFileContent(result.content ?? "");
      setFileDirty(false);
      setPreviewMode(isHtmlPath(path) ? "html" : "design");
      setError(null);
    } catch (cause) {
      setError(String(cause));
    }
  }, []);

  const saveFile = useCallback(
    async (announce = true) => {
      if (!filePath) return;
      setSaving(true);
      try {
        await invoke("fs_write_file", {
          path: filePath,
          content: fileContent,
          workspace: null,
          source: "developer",
        });
        setFileDirty(false);
        await invoke("dev_codespace_notify_change", { path: filePath });
        if (announce) setMessage(`Saved ${filePath.split(/[\\/]/).slice(-1)[0]}`);
      } catch (cause) {
        setError(String(cause));
      } finally {
        setSaving(false);
      }
    },
    [fileContent, filePath],
  );

  // Live save: every code change is written almost immediately so the
  // graphical editor and preview follow the code editor without Ctrl+S.
  useEffect(() => {
    if (!filePath || !fileDirty || saving) return;
    const timer = window.setTimeout(() => {
      void saveFile(false);
    }, 20);
    return () => window.clearTimeout(timer);
  }, [fileDirty, filePath, saving, saveFile]);

  const handleCodeChange = useCallback(
    (next: string) => {
      setFileContent(next);
      setFileDirty(true);
      const open = filePathRef.current;
      if (open && designCodePath && samePath(open, designCodePath)) {
        const parsed = codeToDesign(next);
        if (parsed && JSON.stringify(parsed) !== JSON.stringify(designRef.current)) {
          designOriginRef.current = "code";
          setHistory((current) => commitHistory(current, parsed));
        }
      }
    },
    [designCodePath],
  );

  // Watch the codespace so changes from other windows or tools refresh this one.
  useEffect(() => {
    if (!status?.exists) return;
    const root = status.root;
    let stopped = false;
    const unlisteners: (() => void)[] = [];
    void invoke("fs_watch_add", { paths: [root], workspace: null }).catch(() => {});
    const refresh = async (paths: string[]) => {
      if (stopped) return;
      if (designPath && paths.some((p) => samePath(p, designPath))) {
        try {
          const result = await invoke<{ kind: string; content?: string }>("fs_read_file", {
            path: designPath,
            workspace: null,
          });
          if (result.kind === "text" && result.content) {
            const parsed = parseDesign(JSON.parse(result.content));
            if (parsed && JSON.stringify(parsed) !== JSON.stringify(designRef.current)) {
              designOriginRef.current = "code";
              setHistory((current) => commitHistory(current, parsed));
            }
          }
        } catch {
          // Ignore a transient partial write.
        }
      }
      if (designCodePath && paths.some((p) => samePath(p, designCodePath))) {
        // Code edits to the generated component update the graphical editor.
        try {
          const result = await invoke<{ kind: string; content?: string }>("fs_read_file", {
            path: designCodePath,
            workspace: null,
          });
          if (result.kind === "text" && result.content) {
            const parsed = codeToDesign(result.content);
            if (parsed && JSON.stringify(parsed) !== JSON.stringify(designRef.current)) {
              designOriginRef.current = "code";
              setHistory((current) => commitHistory(current, parsed));
            }
          }
        } catch {
          // Ignore a transient partial write.
        }
      }
      if (filePath && !fileDirtyRef.current) {
        const normalized = filePath.replace(/\\/g, "/");
        if (paths.some((p) => p.replace(/\\/g, "/") === normalized)) {
          try {
            const result = await invoke<{ kind: string; content?: string }>("fs_read_file", {
              path: filePath,
              workspace: null,
            });
            if (result.kind === "text") setFileContent(result.content ?? "");
          } catch {
            // Ignore a vanished file.
          }
        }
      }
    };
    void listen<{ paths: string[] }>("fs:changed", ({ payload }) => {
      void refresh(payload.paths ?? []);
    }).then((off) => unlisteners.push(off));
    void listen<string | null>("tarex:dev-changed", ({ payload }) => {
      void refresh(payload ? [payload] : [root]);
    }).then((off) => unlisteners.push(off));
    return () => {
      stopped = true;
      for (const off of unlisteners) off();
      void invoke("fs_watch_remove", { paths: [root], workspace: null }).catch(() => {});
    };
  }, [status?.exists, status?.root, designPath, designCodePath, filePath]);

  // Load a saved GitHub token for the pull request form.
  useEffect(() => {
    void invoke<string | null>("secrets_get", {
      service: "tarex-ai",
      account: "github-token",
    })
      .then((token) => {
        if (token) setPrToken(token);
      })
      .catch(() => {});
  }, []);

  const saveToken = useCallback(async () => {
    try {
      await invoke("secrets_set", {
        service: "tarex-ai",
        account: "github-token",
        password: prToken.trim(),
      });
      setMessage("GitHub token saved to the OS keychain.");
    } catch (cause) {
      setError(String(cause));
    }
  }, [prToken]);

  const loadConflicts = useCallback(async () => {
    try {
      const list = await invoke<string[]>("dev_codespace_conflicts");
      setConflicts(list);
    } catch {
      setConflicts([]);
    }
  }, []);

  const deploy = useCallback(
    async (resolution?: "keep_source" | "take_codespace") => {
      setBusy(true);
      setError(null);
      setMessage(null);
      try {
        const count = await invoke<number>("dev_codespace_deploy", {
          resolution: resolution ?? null,
        });
        setConflicts([]);
        setMessage(`Deployed ${count} files to the Tarex source checkout.`);
        await loadStatus();
      } catch (cause) {
        setError(String(cause));
        await loadConflicts();
      } finally {
        setBusy(false);
      }
    },
    [loadConflicts, loadStatus],
  );

  const submitPr = useCallback(async () => {
    if (!status?.source) {
      setError("No source checkout is configured for this codespace.");
      return;
    }
    setBusy(true);
    setError(null);
    setMessage(null);
    setPrUrl(null);
    try {
      const result = await invoke<{ number: number; htmlUrl: string; branch: string }>(
        "github_submit_pr",
        {
          repoRoot: status.source,
          title: prTitle,
          description: prDescription,
          base: prBase,
          token: prToken,
        },
      );
      setPrUrl(result.htmlUrl);
      setMessage(`Pull request #${result.number} opened from ${result.branch}.`);
      await loadStatus();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  }, [loadStatus, prBase, prDescription, prTitle, prToken, status?.source]);

  const closeEnvironment = useCallback(async () => {
    try {
      await invoke("dev_codespace_close");
      setClosePrompt(null);
      await loadStatus();
      setMessage("Development codespace deleted.");
    } catch (cause) {
      setError(String(cause));
    }
  }, [loadStatus]);

  const preserveEnvironment = useCallback(async () => {
    try {
      const path = await invoke<string>("dev_codespace_preserve");
      setMessage(`Preserved development environment at ${path}.`);
      await loadStatus();
    } catch (cause) {
      setError(String(cause));
    }
  }, [loadStatus]);

  const restorePreserved = useCallback(
    async (path: string) => {
      setBusy(true);
      setError(null);
      try {
        await invoke("dev_codespace_restore_preserved", { path });
        await loadStatus();
        setMessage("Restored the preserved development environment.");
      } catch (cause) {
        setError(String(cause));
      } finally {
        setBusy(false);
      }
    },
    [loadStatus],
  );

  const deletePreserved = useCallback(
    async (path: string) => {
      try {
        await invoke("dev_codespace_delete_preserved", { path });
        await loadStatus();
      } catch (cause) {
        setError(String(cause));
      }
    },
    [loadStatus],
  );

  const closeWindow = useCallback(() => {
    forceCloseRef.current = true;
    void getCurrentWindow().close();
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void getCurrentWindow()
      .onCloseRequested((event) => {
        if (forceCloseRef.current) return;
        event.preventDefault();
        if (status?.exists && status.hasUndeployedChanges) {
          setClosePrompt("close");
        } else {
          forceCloseRef.current = true;
          void getCurrentWindow().close();
        }
      })
      .then((off) => {
        if (disposed) off();
        else unlisten = off;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [status?.exists, status?.hasUndeployedChanges]);

  const commit = useCallback((next: DesignDocument) => {
    designOriginRef.current = "graphical";
    setHistory((current) => commitHistory(current, next));
  }, []);
  const undo = useCallback(() => {
    designOriginRef.current = "graphical";
    setHistory((current) => undoHistory(current));
  }, []);
  const redo = useCallback(() => {
    designOriginRef.current = "graphical";
    setHistory((current) => redoHistory(current));
  }, []);
  const previewHtml = useMemo(() => designToHtml(design), [design]);
  const canPreviewHtml = isHtmlPath(filePath);
  const showingHtmlPreview = previewMode === "html" && canPreviewHtml;

  return (
    <div className="flex h-screen min-h-0 flex-col bg-background text-foreground">
      <header className="flex flex-wrap items-center gap-2 border-b border-border/60 px-3 py-2">
        <div className="min-w-0">
          <h1 className="text-[13px] font-semibold">Tarex-UI (Developer)</h1>
          <p className="truncate font-mono text-[10px] text-muted-foreground">
            {status?.root ?? "Loading codespace..."}
          </p>
        </div>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void deploy()}>
            Deploy to app
          </Button>
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void preserveEnvironment()}>
            Preserve and close
          </Button>
          <Button size="sm" variant="destructive" disabled={busy} onClick={() => setClosePrompt("delete")}>
            Delete environment
          </Button>
        </div>
      </header>

      {error ? (
        <div className="border-b border-red-500/30 bg-red-500/10 px-3 py-1.5 text-[11px] text-red-300">
          {error}
        </div>
      ) : null}
      {conflicts.length > 0 ? (
        <div className="flex flex-wrap items-center gap-2 border-b border-amber-500/30 bg-amber-500/10 px-3 py-1.5 text-[11px] text-amber-200">
          <span>
            Source checkout conflicts: {conflicts.join(", ")}. Choose which side wins before deploy.
          </span>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void deploy("keep_source")}
          >
            Keep source files
          </Button>
          <Button
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => void deploy("take_codespace")}
          >
            Take codespace files
          </Button>
        </div>
      ) : null}
      {message ? (
        <div className="border-b border-border/60 bg-card/60 px-3 py-1.5 text-[11px] text-muted-foreground">
          {message}
          {prUrl ? (
            <>
              {" "}
              <a className="underline" href={prUrl} target="_blank" rel="noreferrer">
                {prUrl}
              </a>
            </>
          ) : null}
        </div>
      ) : null}

      {!status?.exists ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-8 text-center">
          <p className="max-w-md text-[12px] text-muted-foreground">
            The development codespace is not active. Start it to copy the Tarex
            source tree into a temporary folder that opens in this Developer
            window.
          </p>
          <Button disabled={busy} onClick={() => void startEnvironment()}>
            {busy ? "Starting..." : "Start development environment"}
          </Button>
          {status && status.preserved.length > 0 ? (
            <div className="w-full max-w-md text-left">
              <div className="mb-1 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
                Preserved environments
              </div>
              {status.preserved.map((path) => (
                <div key={path} className="flex items-center gap-2 py-1 text-[10px] text-muted-foreground">
                  <span className="min-w-0 flex-1 truncate font-mono" title={path}>
                    {path}
                  </span>
                  <Button
                    size="sm"
                    variant="secondary"
                    disabled={busy}
                    onClick={() => void restorePreserved(path)}
                  >
                    Restore
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => void deletePreserved(path)}
                  >
                    Delete
                  </Button>
                </div>
              ))}
            </div>
          ) : null}
        </div>
      ) : (
        <div className="flex min-h-0 flex-1">
          <aside className="w-[240px] shrink-0 overflow-auto border-r border-border/60 bg-card/30 p-2">
            <div className="mb-1 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
              Codespace files
            </div>
            {rootEntries.map((entry) => (
              <TreeNode
                key={entry.name}
                path={joinPath(status.root, entry.name)}
                name={entry.name}
                kind={entry.kind}
                depth={0}
                activePath={filePath}
                onOpenFile={(path) => void openFile(path)}
              />
            ))}
            {status.preserved.length > 0 ? (
              <div className="mt-3 border-t border-border/60 pt-2">
                <div className="mb-1 text-[10px] font-medium uppercase tracking-wide text-muted-foreground">
                  Preserved
                </div>
                {status.preserved.map((path) => (
                  <div key={path} className="mb-1">
                    <div className="truncate font-mono text-[10px] text-muted-foreground" title={path}>
                      {path.split(/[\\/]/).slice(-1)[0]}
                    </div>
                    <div className="mt-0.5 flex gap-1">
                      <Button
                        size="sm"
                        variant="secondary"
                        disabled={busy || status.exists}
                        onClick={() => void restorePreserved(path)}
                      >
                        Restore
                      </Button>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => void deletePreserved(path)}
                      >
                        Delete
                      </Button>
                    </div>
                  </div>
                ))}
              </div>
            ) : null}
          </aside>

          <div className="flex min-h-0 flex-1 flex-col gap-3 overflow-auto p-3">
            <section className="flex min-h-[320px] flex-col rounded-lg border border-border/60 bg-card/30 p-3">
              <div className="mb-2 flex items-center gap-2">
                <div className="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                  Graphical editor
                </div>
                {designCodePath ? (
                  <Button
                    size="sm"
                    variant="secondary"
                    className="ml-auto"
                    onClick={() => void openFile(designCodePath)}
                  >
                    Edit generated code
                  </Button>
                ) : null}
              </div>
              <GraphicalEditor
                doc={design}
                selectedId={selectedId}
                canUndo={history.past.length > 0}
                canRedo={history.future.length > 0}
                onSelect={setSelectedId}
                onCommit={commit}
                onUndo={undo}
                onRedo={redo}
              />
            </section>

            <section className="flex min-h-[260px] flex-col rounded-lg border border-border/60 bg-card/30 p-3">
              <div className="mb-2 flex flex-wrap items-center gap-2">
                <div className="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                  Preview
                </div>
                <Button size="sm" variant="secondary" disabled={history.past.length === 0} onClick={undo}>
                  Undo
                </Button>
                <Button size="sm" variant="secondary" disabled={history.future.length === 0} onClick={redo}>
                  Redo
                </Button>
                {canPreviewHtml ? (
                  <div className="ml-auto flex items-center gap-1">
                    <Button
                      size="sm"
                      variant={showingHtmlPreview ? "secondary" : "default"}
                      onClick={() => setPreviewMode("design")}
                    >
                      Design
                    </Button>
                    <Button
                      size="sm"
                      variant={showingHtmlPreview ? "default" : "secondary"}
                      onClick={() => setPreviewMode("html")}
                    >
                      HTML file
                    </Button>
                  </div>
                ) : null}
              </div>
              <iframe
                title={showingHtmlPreview ? "HTML file preview" : "Development preview"}
                sandbox=""
                srcDoc={showingHtmlPreview ? fileContent : previewHtml}
                className="min-h-[220px] w-full flex-1 rounded border border-border/60 bg-white"
              />
              {showingHtmlPreview ? (
                <div className="mt-1 text-[10px] text-muted-foreground">
                  Previewing {filePath?.split(/[\\/]/).slice(-1)[0]}. Scripts are disabled in the preview.
                </div>
              ) : null}
            </section>

            <section className="flex min-h-[280px] flex-col rounded-lg border border-border/60 bg-card/30 p-3">
              <div className="mb-2 text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                Code editor
              </div>
              <CodeWorkspace
                path={filePath}
                content={fileContent}
                dirty={fileDirty}
                saving={saving}
                onChange={handleCodeChange}
                onSave={() => void saveFile(true)}
              />
            </section>

            <section className="flex flex-col gap-2 rounded-lg border border-border/60 bg-card/30 p-3">
              <div className="text-[11px] font-medium uppercase tracking-wide text-muted-foreground">
                Submit a pull request to Kishir298/Tarex-Ui
              </div>
              <input
                value={prTitle}
                onChange={(event) => setPrTitle(event.target.value)}
                placeholder="Pull request title (required)"
                className="rounded-md border border-border/70 bg-background px-2 py-1.5 text-[12px] text-foreground"
              />
              <textarea
                value={prDescription}
                onChange={(event) => setPrDescription(event.target.value)}
                placeholder="Describe the changes (required)"
                rows={3}
                className="resize-y rounded-md border border-border/70 bg-background px-2 py-1.5 text-[12px] text-foreground"
              />
              <div className="flex flex-wrap items-center gap-2">
                <input
                  value={prToken}
                  onChange={(event) => setPrToken(event.target.value)}
                  type="password"
                  placeholder="GitHub token (stored in OS keychain)"
                  className="min-w-[220px] flex-1 rounded-md border border-border/70 bg-background px-2 py-1.5 font-mono text-[11px] text-foreground"
                />
                <Button size="sm" variant="secondary" onClick={() => void saveToken()}>
                  Save token
                </Button>
                <label className="flex items-center gap-1 text-[11px] text-muted-foreground">
                  Base
                  <input
                    value={prBase}
                    onChange={(event) => setPrBase(event.target.value)}
                    className="w-24 rounded-md border border-border/70 bg-background px-2 py-1 text-[11px] text-foreground"
                  />
                </label>
                <Button
                  size="sm"
                  disabled={busy || !prTitle.trim() || !prDescription.trim() || !prToken.trim()}
                  onClick={() => void submitPr()}
                >
                  {busy ? "Working..." : "Submit pull request"}
                </Button>
              </div>
            </section>
          </div>
        </div>
      )}

      {closePrompt ? (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
          <div className="w-full max-w-md rounded-lg border border-border/70 bg-card p-4 text-[12px] text-foreground">
            {closePrompt === "close" ? (
              <>
                <div className="mb-2 font-semibold">Uncommitted development changes</div>
                <p className="mb-3 text-muted-foreground">
                  This environment has changes that are not deployed. Keep it for recovery, preserve it as a separate local copy, or discard it.
                </p>
                <div className="flex flex-wrap justify-end gap-2">
                  <Button size="sm" variant="secondary" onClick={() => setClosePrompt(null)}>
                    Cancel
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      setClosePrompt(null);
                      closeWindow();
                    }}
                  >
                    Keep and close
                  </Button>
                  <Button
                    size="sm"
                    variant="secondary"
                    onClick={() => {
                      setClosePrompt(null);
                      void preserveEnvironment().then(closeWindow);
                    }}
                  >
                    Preserve and close
                  </Button>
                  <Button
                    size="sm"
                    variant="destructive"
                    onClick={() => {
                      setClosePrompt(null);
                      void closeEnvironment().then(closeWindow);
                    }}
                  >
                    Discard and delete
                  </Button>
                </div>
              </>
            ) : (
              <>
                <div className="mb-2 font-semibold">Delete development environment?</div>
                <p className="mb-3 text-muted-foreground">
                  This deletes the active codespace. Preserved copies are not changed.
                </p>
                <div className="flex justify-end gap-2">
                  <Button size="sm" variant="secondary" onClick={() => setClosePrompt(null)}>
                    Cancel
                  </Button>
                  <Button
                    size="sm"
                    variant="destructive"
                    onClick={() => {
                      setClosePrompt(null);
                      void closeEnvironment();
                    }}
                  >
                    Delete
                  </Button>
                </div>
              </>
            )}
          </div>
        </div>
      ) : null}
    </div>
  );
}
