/** Types and pure helpers for the Task Manager surface. */

export type Capabilities = {
  gpu: boolean;
  gpuUsage: boolean;
  gpuMemory: boolean;
  gpuReason: string | null;
  thermal: boolean;
  thermalReason: string | null;
  loadAverage: boolean;
  loadAverageReason: string | null;
  diskIo: boolean;
  networkSpeed: boolean;
  processOwner: boolean;
  efficiencyMode: boolean;
  efficiencyReason: string | null;
};

export type GpuInfo = {
  name: string | null;
  vendor: string | null;
  model: string | null;
  pci: string | null;
  usage: number | null;
  usedMemory: number | null;
  totalMemory: number | null;
};

export type DiskInfo = {
  name: string;
  mount: string;
  fileSystem: string | null;
  kind: string;
  total: number;
  available: number;
  removable: boolean;
  readBytes: number;
  writtenBytes: number;
};

export type NetworkInfo = {
  name: string;
  receivedTotal: number;
  transmittedTotal: number;
  receiveBps: number | null;
  transmitBps: number | null;
  linkSpeedBps: number | null;
  mac: string | null;
  state: string | null;
};

export type ComponentInfo = {
  label: string;
  temperature: number | null;
  max: number | null;
  critical: number | null;
};

export type SystemInfo = {
  hostname: string | null;
  os: string | null;
  osVersion: string | null;
  kernel: string | null;
  architecture: string;
  uptime: number;
  loadAverage: [number, number, number] | null;
};

export type CpuSummary = {
  brand: string | null;
  physicalCores: number | null;
  logicalCores: number;
  globalUsage: number;
  usage: number[];
  frequencyMhz: number | null;
  temperatureC: number | null;
  temperatureLabel: string | null;
};

export type MemorySummary = {
  total: number;
  used: number;
  available: number;
  swapTotal: number;
  swapUsed: number;
};

export type Summary = {
  cpu: CpuSummary;
  memory: MemorySummary;
  gpus: GpuInfo[];
  disks: DiskInfo[];
  networks: NetworkInfo[];
  components: ComponentInfo[];
  system: SystemInfo;
  capabilities: Capabilities;
  sampledAt: number;
};

export type ProcessInfo = {
  pid: number;
  parent: number | null;
  name: string;
  exe: string | null;
  cpu: number;
  memory: number;
  virtualMemory: number;
  /** Null when the OS does not expose per-process GPU counters. */
  gpu: number | null;
  status: string;
  user: string | null;
  started: number;
  runTime: number;
};

export type ProcessSortKey =
  | "cpu"
  | "memory"
  | "gpu"
  | "name"
  | "pid"
  | "status"
  | "user"
  | "runTime";

export type SortDirection = "asc" | "desc";

export type TaskViewId =
  | "overview"
  | "cpu"
  | "gpu"
  | "memory"
  | "storage"
  | "network"
  | "sensors"
  | "processes";

export type DiskRates = { readBps: number | null; writeBps: number | null };

export function percent(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value))
    return "--";
  return `${value.toFixed(1)}%`;
}

export function bytes(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value))
    return "--";
  const units = ["B", "KB", "MB", "GB", "TB", "PB"];
  const index = Math.min(
    units.length - 1,
    Math.max(0, Math.floor(Math.log2(Math.max(1, value)) / 10)),
  );
  return `${(value / 1024 ** index).toFixed(index > 0 ? 1 : 0)} ${units[index]}`;
}

/** `--` when the OS did not report a rate, never a made-up zero. */
export function rate(value: number | null | undefined): string {
  return value === null || value === undefined ? "--" : `${bytes(value)}/s`;
}

export function linkSpeed(bitsPerSecond: number | null | undefined): string {
  if (bitsPerSecond === null || bitsPerSecond === undefined) return "--";
  const units = ["bps", "Kbps", "Mbps", "Gbps"];
  const index = Math.min(
    units.length - 1,
    Math.max(0, Math.floor(Math.log2(Math.max(1, bitsPerSecond)) / 10)),
  );
  return `${(bitsPerSecond / 1024 ** index).toFixed(index > 0 ? 1 : 0)} ${units[index]}`;
}

export function ratio(
  used: number | undefined,
  total: number | undefined,
): number {
  if (!total || !Number.isFinite(total) || total <= 0) return 0;
  return Math.min(1, Math.max(0, (used ?? 0) / total));
}

/**
 * Sums only the values the OS reported. A metric that was never sampled stays
 * `null` so a graph shows a gap instead of a fabricated zero.
 */
export function sumReported(
  values: readonly (number | null)[] | Iterable<number | null>,
): number | null {
  let total: number | null = null;
  for (const value of values) {
    if (value === null || !Number.isFinite(value)) continue;
    total = (total ?? 0) + Math.max(0, value);
  }
  return total;
}

export function diskKey(disk: DiskInfo): string {
  return `${disk.mount}|${disk.name}`;
}

type DiskCounterSample = {
  read: number;
  written: number;
  at: number;
  readBps: number | null;
  writeBps: number | null;
};

/**
 * Derives per-disk read/write throughput from the cumulative byte counters in
 * the native snapshot. The native disk counters refresh every five seconds, so
 * the rate is measured over the time since the counters actually changed and
 * held until the next change; reporting the raw delta every two seconds would
 * alternate between fake zeroes and spikes.
 */
export class DiskThroughput {
  private readonly previous = new Map<string, DiskCounterSample>();

  sample(disks: readonly DiskInfo[], now: number): Map<string, DiskRates> {
    const rates = new Map<string, DiskRates>();
    const seen = new Set<string>();
    for (const disk of disks) {
      const key = diskKey(disk);
      seen.add(key);
      const last = this.previous.get(key);
      if (!last) {
        this.previous.set(key, {
          read: disk.readBytes,
          written: disk.writtenBytes,
          at: now,
          readBps: null,
          writeBps: null,
        });
        rates.set(key, { readBps: null, writeBps: null });
        continue;
      }
      if (disk.readBytes === last.read && disk.writtenBytes === last.written) {
        rates.set(key, { readBps: last.readBps, writeBps: last.writeBps });
        continue;
      }
      const elapsed = (now - last.at) / 1000;
      if (elapsed < 0.25) {
        rates.set(key, { readBps: last.readBps, writeBps: last.writeBps });
        continue;
      }
      const readBps = counterRate(disk.readBytes, last.read, elapsed);
      const writeBps = counterRate(disk.writtenBytes, last.written, elapsed);
      this.previous.set(key, {
        read: disk.readBytes,
        written: disk.writtenBytes,
        at: now,
        readBps,
        writeBps,
      });
      rates.set(key, { readBps, writeBps });
    }
    for (const key of [...this.previous.keys()]) {
      if (!seen.has(key)) this.previous.delete(key);
    }
    return rates;
  }

  reset(): void {
    this.previous.clear();
  }
}

/** A counter that went backwards was reset (remounted volume), so no rate. */
function counterRate(
  current: number,
  previous: number,
  elapsedSeconds: number,
): number | null {
  if (!Number.isFinite(current) || !Number.isFinite(previous)) return null;
  if (current < previous || elapsedSeconds <= 0) return null;
  return Math.round((current - previous) / elapsedSeconds);
}

export function duration(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds))
    return "--";
  const total = Math.max(0, Math.floor(seconds));
  const days = Math.floor(total / 86_400);
  const hours = Math.floor(total / 3_600) % 24;
  const minutes = Math.floor(total / 60) % 60;
  if (days > 0) return `${days}d ${hours}h ${minutes}m`;
  if (hours > 0) return `${hours}h ${minutes}m`;
  return `${minutes}m ${total % 60}s`;
}

export function gpuLabel(gpu: GpuInfo): string {
  return (
    gpu.name ?? gpu.model ?? gpu.vendor ?? (gpu.pci ? `GPU ${gpu.pci}` : "GPU")
  );
}

export function processMatches(process: ProcessInfo, query: string): boolean {
  const needle = query.trim().toLowerCase();
  if (!needle) return true;
  return (
    process.name.toLowerCase().includes(needle) ||
    String(process.pid).includes(needle) ||
    (process.user?.toLowerCase().includes(needle) ?? false) ||
    (process.exe?.toLowerCase().includes(needle) ?? false)
  );
}

export function sortProcesses(
  processes: readonly ProcessInfo[],
  key: ProcessSortKey,
  direction: SortDirection,
): ProcessInfo[] {
  const factor = direction === "asc" ? 1 : -1;
  return [...processes].sort((a, b) => {
    switch (key) {
      case "name":
        return a.name.localeCompare(b.name) * factor;
      case "status":
        return a.status.localeCompare(b.status) * factor;
      case "user":
        return (a.user ?? "").localeCompare(b.user ?? "") * factor;
      case "pid":
        return (a.pid - b.pid) * factor;
      case "runTime":
        return (a.runTime - b.runTime) * factor;
      case "memory":
        return (a.memory - b.memory) * factor;
      case "gpu":
        // An unreported GPU reading sorts below a real zero, never above it.
        return ((a.gpu ?? -1) - (b.gpu ?? -1)) * factor;
    }
    return (a.cpu - b.cpu) * factor;
  });
}

/**
 * Splits a command line into arguments without invoking a shell. Quotes are
 * stripped; backslashes are literal so Windows paths survive.
 */
export function parseArguments(input: string): string[] {
  const args: string[] = [];
  let current = "";
  let quote: '"' | "'" | null = null;
  let hasContent = false;
  for (const character of input) {
    if (quote) {
      if (character === quote) quote = null;
      else current += character;
      continue;
    }
    if (character === '"' || character === "'") {
      quote = character;
      hasContent = true;
      continue;
    }
    if (/\s/.test(character)) {
      if (hasContent) {
        args.push(current);
        current = "";
        hasContent = false;
      }
      continue;
    }
    current += character;
    hasContent = true;
  }
  if (quote) throw new Error("Unclosed quote in arguments.");
  if (hasContent) args.push(current);
  return args;
}

/** Human-readable reasons for anything the OS did not supply. */
export function capabilityNotes(capabilities: Capabilities): string[] {
  const notes: string[] = [];
  if (!capabilities.gpu && capabilities.gpuReason)
    notes.push(capabilities.gpuReason);
  if (!capabilities.gpuUsage && capabilities.gpu) {
    notes.push(
      "GPU usage is not exposed by this driver; memory and identity may still be available.",
    );
  }
  if (!capabilities.gpuMemory && capabilities.gpu) {
    notes.push("GPU memory totals are not exposed by this driver.");
  }
  if (!capabilities.thermal && capabilities.thermalReason)
    notes.push(capabilities.thermalReason);
  if (!capabilities.loadAverage && capabilities.loadAverageReason) {
    notes.push(capabilities.loadAverageReason);
  }
  if (!capabilities.processOwner)
    notes.push("Process owners are not available on this system.");
  if (!capabilities.efficiencyMode && capabilities.efficiencyReason) {
    notes.push(capabilities.efficiencyReason);
  }
  return notes;
}

const MONITOR_INTERVAL_MS = 1_000;
const MONITOR_INTERVAL_EFFICIENCY_MS = 5_000;
const PROCESS_INTERVAL_MS = 1_000;
const PROCESS_INTERVAL_OFFSCREEN_MS = 3_000;
const PROCESS_INTERVAL_EFFICIENCY_MS = 6_000;

export function monitorIntervalMs(efficiencyMode: boolean): number {
  return efficiencyMode ? MONITOR_INTERVAL_EFFICIENCY_MS : MONITOR_INTERVAL_MS;
}

/**
 * The process list is the expensive sample, so it slows down whenever its table
 * is not on screen. A closed Task Manager clears both timers in
 * `useSystemMonitor`, which is the zero-cost case.
 */
export function processIntervalMs(
  efficiencyMode: boolean,
  visible: boolean,
): number {
  if (efficiencyMode) return PROCESS_INTERVAL_EFFICIENCY_MS;
  return visible ? PROCESS_INTERVAL_MS : PROCESS_INTERVAL_OFFSCREEN_MS;
}

/**
 * Classification and grouping run on the metadata the native snapshot already
 * reports. Nothing here depends on a visible window: an application with no
 * window that is burning CPU is still active.
 */

export type ProcessClass =
  | "application-active"
  | "application-idle"
  | "background"
  | "suspended"
  | "service"
  | "system";

export type ProcessBucket = "all" | "active" | "background";

/** A process using at least this much CPU in the last sample is doing work. */
export const ACTIVE_CPU_PERCENT = 0.5;

const KERNEL_NAMES = new Set([
  "kernel_task",
  "kernel_task_x",
  "kthreadd",
  "system idle process",
  "system",
  "registry",
  "memory compression",
  "smss.exe",
  "init",
]);

const SERVICE_NAMES = new Set([
  "launchd",
  "launchd_sim",
  "windowserver",
  "loginwindow",
  "svchost.exe",
  "lsass.exe",
  "csrss.exe",
  "wininit.exe",
  "services.exe",
  "winlogon.exe",
  "dwm.exe",
  "systemd",
  "systemd-journald",
  "systemd-logind",
  "dbus-daemon",
  "udevd",
  "cron",
  "sshd",
]);

const SYSTEM_PATH_PREFIXES = [
  "/system/",
  "/usr/libexec/",
  "/usr/lib/systemd/",
  "/lib/systemd/",
  "/usr/sbin/",
  "/sbin/",
  "c:\\windows\\system32\\",
  "c:\\windows\\syswow64\\",
  "c:\\windows\\",
];

const SUSPENDED_STATUSES = new Set(["stopped", "suspended"]);

export function processBasename(process: ProcessInfo): string {
  const source = process.exe ?? process.name;
  return source.split(/[\\/]/).pop() || process.name;
}

function pathOf(process: ProcessInfo): string {
  return (process.exe ?? "").replace(/\\/g, "/").toLowerCase();
}

/**
 * macOS bundle root, so every helper binary of one application shares an
 * identity. Chrome, Discord and every other Electron app nest helpers under
 * the same `.app`, which is the strongest application identity the OS exposes.
 */
export function applicationBundle(process: ProcessInfo): string | null {
  const path = (process.exe ?? "").replace(/\\/g, "/");
  const match = /\.app(?:\/|$)/i.exec(path);
  if (!match || match.index === undefined) return null;
  return path.slice(0, match.index + 4);
}

function isSystemPath(process: ProcessInfo): boolean {
  const path = pathOf(process);
  if (!path) return false;
  return SYSTEM_PATH_PREFIXES.some((prefix) => path.startsWith(prefix));
}

function isKernelThread(process: ProcessInfo): boolean {
  return process.name.startsWith("[") && process.name.endsWith("]");
}

export function classifyProcess(process: ProcessInfo): ProcessClass {
  if (SUSPENDED_STATUSES.has(process.status.toLowerCase())) return "suspended";

  const name = process.name.toLowerCase();
  if (
    isKernelThread(process) ||
    KERNEL_NAMES.has(name) ||
    (/^kworker/.test(name) && process.exe === null)
  ) {
    return "system";
  }
  if (SERVICE_NAMES.has(name) || isSystemPath(process)) {
    return process.parent !== null && process.parent > 1 ? "service" : "system";
  }

  const working = process.cpu >= ACTIVE_CPU_PERCENT;
  if (applicationBundle(process) || process.exe !== null) {
    return working ? "application-active" : "application-idle";
  }
  return working ? "application-active" : "background";
}

const CLASS_LABELS: Record<ProcessClass, string> = {
  "application-active": "Active application",
  "application-idle": "Background application",
  background: "Background process",
  suspended: "Suspended",
  service: "System service",
  system: "System process",
};

export function processClassLabel(processClass: ProcessClass): string {
  return CLASS_LABELS[processClass];
}

/** Active means doing work now or presenting the user's session, never "has a window". */
export function bucketOf(process: ProcessInfo): Exclude<ProcessBucket, "all"> {
  const processClass = classifyProcess(process);
  if (processClass === "suspended") return "background";
  if (processClass === "application-active") return "active";
  return process.cpu >= ACTIVE_CPU_PERCENT ? "active" : "background";
}

export function inBucket(process: ProcessInfo, bucket: ProcessBucket): boolean {
  return bucket === "all" || bucketOf(process) === bucket;
}

export function filterProcesses(
  processes: readonly ProcessInfo[],
  query: string,
  bucket: ProcessBucket = "all",
): ProcessInfo[] {
  return processes.filter(
    (process) => processMatches(process, query) && inBucket(process, bucket),
  );
}

export type ProcessGroupKind = "application" | "process" | "service" | "system";

export type ProcessGroup = {
  id: string;
  label: string;
  kind: ProcessGroupKind;
  main: ProcessInfo;
  members: ProcessInfo[];
  count: number;
  cpu: number;
  memory: number;
  gpu: number | null;
  protectedCount: number;
};

/**
 * Group identity is the executable or application bundle, never the display
 * name: two unrelated programs that happen to share a name stay apart, and a
 * process without an executable path is its own group.
 */
export function groupIdentity(process: ProcessInfo): { id: string; label: string } {
  const bundle = applicationBundle(process);
  if (bundle) {
    const label = bundle.split("/").pop() ?? bundle;
    return { id: `app:${bundle.toLowerCase()}`, label: label.replace(/\.app$/i, "") };
  }
  if (process.exe) {
    const exe = process.exe.toLowerCase();
    return { id: `exe:${exe}`, label: process.name };
  }
  return { id: `pid:${process.pid}`, label: process.name };
}

function groupKind(process: ProcessInfo): ProcessGroupKind {
  if (applicationBundle(process)) return "application";
  const processClass = classifyProcess(process);
  if (processClass === "system") return "system";
  if (processClass === "service") return "service";
  return "process";
}

export function groupProcesses(
  processes: readonly ProcessInfo[],
): ProcessGroup[] {
  const byId = new Map<string, ProcessInfo[]>();
  for (const process of processes) {
    const { id } = groupIdentity(process);
    const members = byId.get(id);
    if (members) members.push(process);
    else byId.set(id, [process]);
  }

  const groups: ProcessGroup[] = [];
  for (const [id, members] of byId) {
    // The oldest member is the main process: helpers start after their parent.
    members.sort(
      (a, b) => a.started - b.started || a.pid - b.pid,
    );
    const main = members[0];
    let cpu = 0;
    let memory = 0;
    let gpu: number | null = null;
    let protectedCount = 0;
    for (const member of members) {
      cpu += member.cpu;
      memory += member.memory;
      if (member.gpu !== null) gpu = (gpu ?? 0) + member.gpu;
      if (member.started === 0) protectedCount += 1;
    }
    groups.push({
      id,
      label: groupIdentity(main).label,
      kind: groupKind(main),
      main,
      members,
      count: members.length,
      cpu,
      memory,
      gpu,
      protectedCount,
    });
  }
  return groups;
}

/** Groups sort as one row, so the aggregate decides the order. */
export function sortGroups(
  groups: readonly ProcessGroup[],
  key: ProcessSortKey,
  direction: SortDirection,
): ProcessGroup[] {
  const factor = direction === "asc" ? 1 : -1;
  return [...groups].sort((a, b) => {
    switch (key) {
      case "name":
        return a.label.localeCompare(b.label) * factor;
      case "status":
        return a.main.status.localeCompare(b.main.status) * factor;
      case "user":
        return (a.main.user ?? "").localeCompare(b.main.user ?? "") * factor;
      case "pid":
        return (a.main.pid - b.main.pid) * factor;
      case "runTime":
        return (a.main.runTime - b.main.runTime) * factor;
      case "memory":
        return (a.memory - b.memory) * factor;
      case "gpu":
        return ((a.gpu ?? -1) - (b.gpu ?? -1)) * factor;
    }
    return (a.cpu - b.cpu) * factor;
  });
}
