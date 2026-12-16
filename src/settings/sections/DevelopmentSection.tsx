import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { SectionHeader } from "../components/SectionHeader";
import { SettingRow } from "../components/SettingRow";

type DevStatus = {
  root: string;
  source: string | null;
  target: string;
  config: string;
  log: string;
  building: boolean;
  exitCode: number | null;
  artifact: string | null;
  logTail: string[];
};

const POLL_MS = 2_000;

/**
 * Create, build and launch a separate Tarex instance. Every action is explicit:
 * saving a path, building and launching are separate commands, and reset only
 * removes the development root. Nothing here can modify the installed app.
 */
export function DevelopmentSection() {
  const [status, setStatus] = useState<DevStatus | null>(null);
  const [source, setSource] = useState("");
  const [busy, setBusy] = useState(false);
  const [resetting, setResetting] = useState(false);
  const touched = useRef(false);

  const load = useCallback(async () => {
    try {
      const next = await invoke<DevStatus>("dev_workspace_status");
      setStatus(next);
      if (!touched.current) setSource(next.source ?? "");
    } catch (cause) {
      toast.error(String(cause));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!status?.building) return;
    const timer = setInterval(() => void load(), POLL_MS);
    return () => clearInterval(timer);
  }, [status?.building, load]);

  const run = useCallback(
    async (command: string, args?: Record<string, unknown>) => {
      setBusy(true);
      try {
        await invoke(command, args);
        await load();
      } catch (cause) {
        toast.error(String(cause));
      } finally {
        setBusy(false);
      }
    },
    [load],
  );

  const prepare = () =>
    run("dev_workspace_prepare", { source }).then(() =>
      toast.success("Development workspace prepared"),
    );

  const build = () =>
    run("dev_workspace_build").then(() =>
      toast.success("Development build started. The log below updates live."),
    );

  const openDeveloper = useCallback(async () => {
    setBusy(true);
    try {
      await invoke("dev_codespace_start", { source: source.trim() || null });
      await invoke("dev_codespace_open_window");
      toast.success("Opened the Tarex-UI (Developer) window");
    } catch (cause) {
      toast.error(String(cause));
    } finally {
      setBusy(false);
    }
  }, [source]);

  const launch = useCallback(async () => {
    try {
      const artifact = await invoke<string>("dev_workspace_launch");
      toast.success(`Launched ${artifact}`);
    } catch (cause) {
      toast.error(String(cause));
    }
  }, []);

  const reset = useCallback(async () => {
    setBusy(true);
    try {
      await invoke("dev_workspace_reset");
      touched.current = false;
      setSource("");
      await load();
      toast.success("Development workspace removed");
    } catch (cause) {
      toast.error(String(cause));
    } finally {
      setBusy(false);
      setResetting(false);
    }
  }, [load]);

  const building = status?.building ?? false;
  const ready = Boolean(status?.source);

  return (
    <div className="flex flex-col gap-4">
      <SectionHeader
        title="Development"
        description="Build and run a separate Tarex instance without touching the installed app. It uses its own identity, data directory, keychain entries and build output."
      />

      <SettingRow
        title="Source repository"
        description="A Tarex checkout with package.json and src-tauri/tauri.conf.json."
      >
        <div className="flex items-center gap-2">
          <Input
            value={source}
            onChange={(event) => {
              touched.current = true;
              setSource(event.target.value);
            }}
            placeholder="/path/to/tarex-ui"
            className="h-8 w-[260px] font-mono text-[11px]"
            aria-label="Development source repository"
          />
          <Button
            size="sm"
            disabled={busy || building || source.trim().length === 0}
            onClick={() => void prepare()}
          >
            Save and prepare
          </Button>
        </div>
      </SettingRow>

      <SettingRow
        title="Build"
        description="Compiles into the development target directory. The stable app is never written to."
      >
        <div className="flex items-center gap-2">
          <Button
            size="sm"
            variant="secondary"
            disabled={!ready || busy || building}
            onClick={() => void build()}
          >
            {building ? "Building…" : "Build development"}
          </Button>
          <Button
            size="sm"
            variant="secondary"
            disabled={!status?.artifact}
            onClick={() => void launch()}
          >
            Launch development
          </Button>
        </div>
      </SettingRow>

      <SettingRow
        title="Developer environment"
        description="Copies the Tarex source tree into a temporary codespace and opens the graphical Developer window. Closing that window deletes the codespace."
      >
        <Button
          size="sm"
          variant="secondary"
          disabled={busy || building}
          onClick={() => void openDeveloper()}
        >
          Open Developer environment
        </Button>
      </SettingRow>

      <SettingRow
        title="Reset"
        description="Deletes the development root, its build output, data and logs. The installed app is untouched."
      >
        <Button
          size="sm"
          variant="destructive"
          disabled={busy || building}
          onClick={() => setResetting(true)}
        >
          Remove development workspace
        </Button>
      </SettingRow>

      {status ? (
        <div className="flex flex-col gap-1 rounded-lg border border-border/60 bg-card/60 px-3 py-2.5 font-mono text-[10.5px] text-muted-foreground">
          <span>root: {status.root}</span>
          <span>target: {status.target}</span>
          <span>config: {status.config}</span>
          <span>log: {status.log}</span>
          <span>
            build:{" "}
            {building
              ? "running"
              : status.exitCode === null
                ? "not started"
                : `exit ${status.exitCode}`}
          </span>
          <span>artifact: {status.artifact ?? "none yet"}</span>
        </div>
      ) : null}

      {status && status.logTail.length > 0 ? (
        <pre className="max-h-56 overflow-auto rounded-lg border border-border/60 bg-card/60 px-3 py-2 font-mono text-[10px] leading-relaxed text-muted-foreground">
          {status.logTail.join("\n")}
        </pre>
      ) : null}

      <p className="text-[10.5px] leading-relaxed text-muted-foreground">
        Publishing is deliberately separate and is not available here. This
        section never commits, pushes, tags or replaces the stable install.
      </p>

      <AlertDialog open={resetting} onOpenChange={setResetting}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Remove the development workspace?</AlertDialogTitle>
            <AlertDialogDescription>
              This deletes the development build output, its data directory and
              its logs. Your source repository and the installed app are not
              touched.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>Cancel</AlertDialogCancel>
            <AlertDialogAction disabled={busy} onClick={() => void reset()}>
              Remove workspace
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
