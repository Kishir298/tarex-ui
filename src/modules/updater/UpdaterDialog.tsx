import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Progress } from "@/components/ui/progress";
import { useComposer } from "@/modules/ai/lib/composer";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useUpdater } from "./useUpdater";

const RELEASES_URL = "https://github.com/Kishir298/tarex-ui/releases/latest";

function ReleaseNotes({ notes }: { notes?: string }) {
  if (!notes?.trim()) return null;
  return (
    <div className="max-h-48 overflow-y-auto rounded-md border border-border/60 bg-muted/30 px-3 py-2 text-xs leading-relaxed whitespace-pre-wrap text-muted-foreground">
      {notes.trim()}
    </div>
  );
}

export function UpdaterDialog({
  beforeInstall,
}: {
  beforeInstall: () => Promise<void>;
}) {
  const {
    status,
    open,
    check,
    download,
    install,
    close,
    postpone,
    skipVersion,
  } = useUpdater();
  const composer = useComposer();
  const locked = status.kind === "installing";
  const downloading = status.kind === "downloading";
  const percent =
    downloading && status.contentLength
      ? Math.min(100, (status.downloaded / status.contentLength) * 100)
      : null;
  const guardedInstall = async () => {
    if (composer.isBusy)
      throw new Error("Wait for the AI task to finish before installing.");
    if (composer.value.trim() || composer.files.length)
      throw new Error("Send or clear the AI draft before installing.");
    await beforeInstall();
  };
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!value && !locked) {
          if (status.kind === "available") postpone();
          else close();
        }
      }}
    >
      <DialogContent
        className="sm:max-w-[440px]"
        onInteractOutside={(event) => {
          if (locked) event.preventDefault();
        }}
        onEscapeKeyDown={(event) => {
          if (locked) event.preventDefault();
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {status.kind === "available"
              ? `Tarex UI ${status.version} is available`
              : status.kind === "ready"
                ? `Tarex UI ${status.version} is ready`
                : downloading
                  ? "Downloading update"
                  : status.kind === "checking"
                    ? "Checking for updates"
                    : locked
                      ? "Installing update"
                      : status.kind === "error"
                        ? "Update could not finish"
                        : status.kind === "manual"
                          ? "Package update"
                          : "Tarex UI is up to date"}
          </DialogTitle>
          <DialogDescription>
            {status.kind === "available"
              ? "A newer stable release is available. Save your work before updating."
              : status.kind === "ready"
                ? "The download and its signature have been verified. Save your work and finish running commands before installing and restarting."
                : status.kind === "error"
                  ? status.message
                  : status.kind === "manual"
                    ? "Automatic updates are supported by the Linux AppImage. Install the latest DEB/RPM with your package manager."
                    : downloading
                      ? `${(status.downloaded / 1048576).toFixed(1)} MB downloaded${percent !== null ? ` (${percent.toFixed(0)}%)` : ""}`
                      : locked
                        ? "Tarex UI will restart when installation finishes."
                        : status.kind === "checking"
                          ? "Checking the signed release channel."
                          : "No newer release is available."}
          </DialogDescription>
        </DialogHeader>
        {(status.kind === "available" || status.kind === "ready") && (
          <ReleaseNotes notes={status.body} />
        )}
        {downloading && <Progress value={percent ?? undefined} />}
        <DialogFooter>
          {status.kind === "available" && (
            <>
              <Button variant="ghost" onClick={postpone}>
                Remind me later
              </Button>
              <Button
                variant="ghost"
                onClick={() => skipVersion(status.version)}
              >
                Skip this version
              </Button>
              <Button onClick={() => void download()}>Update now</Button>
            </>
          )}
          {status.kind === "ready" && (
            <>
              <Button variant="ghost" onClick={close}>
                Later
              </Button>
              <Button onClick={() => void install(guardedInstall)}>
                Install &amp; restart
              </Button>
            </>
          )}
          {downloading && (
            <Button variant="ghost" onClick={close}>
              Later
            </Button>
          )}
          {status.kind === "error" && (
            <Button onClick={() => void check({ manual: true })}>
              Try again
            </Button>
          )}
          {status.kind === "manual" && (
            <Button onClick={() => void openUrl(RELEASES_URL)}>
              Download package
            </Button>
          )}
          {(status.kind === "idle" ||
            status.kind === "checking" ||
            status.kind === "uptodate" ||
            locked) &&
            !locked && (
              <Button variant="ghost" onClick={() => void check({ manual: true })}>
                Check again
              </Button>
            )}
          {!locked &&
            (status.kind === "idle" ||
              status.kind === "uptodate" ||
              status.kind === "manual") && (
              <Button variant="ghost" onClick={close}>
                Close
              </Button>
            )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
