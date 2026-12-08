import { describe, expect, it } from "vitest";
import {
  applicationBundle,
  bucketOf,
  capabilityNotes,
  classifyProcess,
  DiskThroughput,
  diskKey,
  duration,
  filterProcesses,
  gpuLabel,
  groupIdentity,
  groupProcesses,
  linkSpeed,
  parseArguments,
  percent,
  processClassLabel,
  processIntervalMs,
  processMatches,
  rate,
  ratio,
  sortGroups,
  sortProcesses,
  sumReported,
  type Capabilities,
  type DiskInfo,
  type ProcessInfo,
} from "./model";

const process = (overrides: Partial<ProcessInfo>): ProcessInfo => ({
  pid: 1,
  parent: null,
  name: "node",
  exe: null,
  cpu: 0,
  memory: 0,
  virtualMemory: 0,
  gpu: null,
  status: "Sleeping",
  user: null,
  started: 1,
  runTime: 60,
  ...overrides,
});

const disk = (overrides: Partial<DiskInfo>): DiskInfo => ({
  name: "disk0",
  mount: "/",
  fileSystem: "ext4",
  kind: "SSD",
  total: 1_000,
  available: 400,
  removable: false,
  readBytes: 0,
  writtenBytes: 0,
  ...overrides,
});

const capabilities: Capabilities = {
  gpu: false,
  gpuUsage: false,
  gpuMemory: false,
  gpuReason: "No GPU was reported by the operating system.",
  thermal: true,
  thermalReason: null,
  loadAverage: false,
  loadAverageReason: "Windows does not report a system load average.",
  diskIo: true,
  networkSpeed: false,
  processOwner: false,
  efficiencyMode: true,
  efficiencyReason: null,
};

describe("task manager model", () => {
  it("sorts processes by the requested column without mutating the input", () => {
    const input = [
      process({ pid: 3, name: "zeta", cpu: 2 }),
      process({ pid: 1, name: "alpha", cpu: 40 }),
      process({ pid: 2, name: "beta", cpu: 10 }),
    ];
    expect(
      sortProcesses(input, "cpu", "desc").map((entry) => entry.pid),
    ).toEqual([1, 2, 3]);
    expect(
      sortProcesses(input, "name", "asc").map((entry) => entry.name),
    ).toEqual(["alpha", "beta", "zeta"]);
    expect(input.map((entry) => entry.pid)).toEqual([3, 1, 2]);
  });

  it("sorts GPU usage with unreported readings last", () => {
    const input = [
      process({ pid: 1, gpu: null }),
      process({ pid: 2, gpu: 0 }),
      process({ pid: 3, gpu: 42.5 }),
    ];
    expect(
      sortProcesses(input, "gpu", "desc").map((entry) => entry.pid),
    ).toEqual([3, 2, 1]);
    expect(
      sortProcesses(input, "gpu", "asc").map((entry) => entry.pid),
    ).toEqual([1, 2, 3]);
  });

  it("filters by name, pid, owner and executable path", () => {
    const entry = process({
      pid: 4242,
      name: "Code",
      user: "ada",
      exe: "C:\\Program Files\\Code\\Code.exe",
    });
    expect(processMatches(entry, "code")).toBe(true);
    expect(processMatches(entry, "4242")).toBe(true);
    expect(processMatches(entry, "ada")).toBe(true);
    expect(processMatches(entry, "program files")).toBe(true);
    expect(processMatches(entry, "firefox")).toBe(false);
    expect(processMatches(entry, "  ")).toBe(true);
  });

  it("never renders an unreported metric as zero", () => {
    expect(percent(null)).toBe("--");
    expect(percent(Number.NaN)).toBe("--");
    expect(percent(12.34)).toBe("12.3%");
    expect(rate(null)).toBe("--");
    expect(rate(2048)).toBe("2.0 KB/s");
    expect(linkSpeed(null)).toBe("--");
    expect(linkSpeed(1_000_000_000)).toBe("953.7 Mbps");
    expect(ratio(4, 0)).toBe(0);
    expect(duration(90)).toBe("1m 30s");
  });

  it("parses arguments without a shell and keeps quoted Windows paths", () => {
    expect(parseArguments("")).toEqual([]);
    expect(parseArguments("--flag value")).toEqual(["--flag", "value"]);
    expect(
      parseArguments('"C:\\Program Files\\App.exe" --x "two words"'),
    ).toEqual(["C:\\Program Files\\App.exe", "--x", "two words"]);
    expect(parseArguments("'single quoted'")).toEqual(["single quoted"]);
    expect(() => parseArguments('"unclosed')).toThrow("Unclosed quote");
  });

  it("reports only real capability reasons", () => {
    const notes = capabilityNotes(capabilities);
    expect(notes).toContain("No GPU was reported by the operating system.");
    expect(notes).toContain("Windows does not report a system load average.");
    expect(notes).not.toContain(
      "GPU memory totals are not exposed by this driver.",
    );
    const withGpu = { ...capabilities, gpu: true, gpuReason: null };
    expect(capabilityNotes(withGpu)).not.toContain(
      "No GPU was reported by the operating system.",
    );
    expect(
      capabilityNotes({
        ...withGpu,
        gpuUsage: true,
        gpuMemory: true,
        loadAverage: true,
        loadAverageReason: null,
        processOwner: true,
      }),
    ).toEqual([]);
  });

  it("labels a GPU from real identity fields", () => {
    expect(
      gpuLabel({
        name: "NVIDIA GeForce RTX 4070",
        vendor: "NVIDIA",
        model: "GeForce RTX 4070",
        pci: "0000:01:00.0",
        usage: 10,
        usedMemory: 1024,
        totalMemory: 8192,
      }),
    ).toBe("NVIDIA GeForce RTX 4070");
    expect(
      gpuLabel({
        name: null,
        vendor: null,
        model: null,
        pci: "0000:01:00.0",
        usage: null,
        usedMemory: null,
        totalMemory: null,
      }),
    ).toBe("GPU 0000:01:00.0");
  });

  it("sums only reported values and keeps unsampled metrics null", () => {
    expect(sumReported([])).toBeNull();
    expect(sumReported([null, null])).toBeNull();
    expect(sumReported([100, null, 50])).toBe(150);
    expect(sumReported([0, null])).toBe(0);
    expect(sumReported([Number.NaN, 12])).toBe(12);
    expect(sumReported([-5, 10])).toBe(10);
  });

  it("derives disk throughput from cumulative counters only after a real interval", () => {
    const tracker = new DiskThroughput();
    const first = tracker.sample([disk({ readBytes: 1_000, writtenBytes: 500 })], 0);
    expect(first.get(diskKey(disk({})))).toEqual({
      readBps: null,
      writeBps: null,
    });

    const unchanged = tracker.sample(
      [disk({ readBytes: 1_000, writtenBytes: 500 })],
      2_000,
    );
    expect(unchanged.get(diskKey(disk({})))?.readBps).toBeNull();

    const changed = tracker.sample(
      [disk({ readBytes: 5_000, writtenBytes: 1_500 })],
      6_000,
    );
    expect(changed.get(diskKey(disk({})))).toEqual({
      readBps: 667,
      writeBps: 167,
    });

    const held = tracker.sample(
      [disk({ readBytes: 5_000, writtenBytes: 1_500 })],
      8_000,
    );
    expect(held.get(diskKey(disk({})))?.readBps).toBe(667);
  });

  it("ignores a remounted volume counter reset and drops vanished disks", () => {
    const tracker = new DiskThroughput();
    tracker.sample([disk({ readBytes: 9_000 })], 0);
    const reset = tracker.sample([disk({ readBytes: 10 })], 5_000);
    expect(reset.get(diskKey(disk({})))?.readBps).toBeNull();

    tracker.sample([], 10_000);
    const remounted = tracker.sample([disk({ readBytes: 1_010 })], 11_000);
    expect(remounted.get(diskKey(disk({})))?.readBps).toBeNull();
  });
});

describe("process classification", () => {
  it("recognises kernel threads and system services by metadata", () => {
    expect(classifyProcess(process({ name: "[kworker/0:1]", pid: 42 }))).toBe(
      "system",
    );
    expect(
      classifyProcess(
        process({ name: "launchd", pid: 1, exe: "/sbin/launchd", parent: 0 }),
      ),
    ).toBe("system");
    expect(
      classifyProcess(
        process({ name: "systemd", pid: 1, exe: "/usr/lib/systemd/systemd" }),
      ),
    ).toBe("system");
    expect(
      classifyProcess(
        process({
          name: "svchost.exe",
          pid: 900,
          parent: 700,
          exe: "C:\\Windows\\System32\\svchost.exe",
        }),
      ),
    ).toBe("service");
  });

  it("separates active applications from idle ones by measured work", () => {
    const app = {
      name: "Code",
      exe: "/Applications/Visual Studio Code.app/Contents/MacOS/Electron",
    };
    expect(classifyProcess(process({ ...app, cpu: 12 }))).toBe(
      "application-active",
    );
    expect(classifyProcess(process({ ...app, cpu: 0 }))).toBe(
      "application-idle",
    );
    expect(processClassLabel("application-idle")).toBe("Background application");
  });

  it("marks stopped processes suspended instead of idle", () => {
    expect(classifyProcess(process({ status: "Suspended" }))).toBe("suspended");
    expect(classifyProcess(process({ status: "Stopped" }))).toBe("suspended");
  });

  it("never calls a busy background process inactive just for lacking a window", () => {
    const daemon = process({
      name: "backup-worker",
      exe: "/opt/backup/worker",
      cpu: 7.5,
      status: "Running",
    });
    expect(bucketOf(daemon)).toBe("active");

    const idle = process({
      name: "backup-worker",
      exe: "/opt/backup/worker",
      cpu: 0,
      status: "Sleeping",
    });
    expect(bucketOf(idle)).toBe("background");
  });

  it("keeps suspended processes out of the active bucket", () => {
    expect(bucketOf(process({ status: "Suspended", cpu: 9 }))).toBe(
      "background",
    );
  });

  it("filters by bucket and query together", () => {
    const busy = process({ pid: 10, name: "worker", cpu: 20 });
    const quiet = process({ pid: 11, name: "worker-idle", cpu: 0 });
    expect(filterProcesses([busy, quiet], "worker", "active")).toEqual([busy]);
    expect(filterProcesses([busy, quiet], "worker", "background")).toEqual([
      quiet,
    ]);
    expect(filterProcesses([busy, quiet], "worker")).toHaveLength(2);
  });
});

describe("process grouping", () => {
  const chromeMain = process({
    pid: 100,
    parent: 1,
    name: "Google Chrome",
    exe: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    cpu: 4,
    memory: 200,
    started: 10,
  });
  const chromeRenderer = process({
    pid: 101,
    parent: 100,
    name: "Google Chrome Helper (Renderer)",
    exe: "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)",
    cpu: 6,
    memory: 300,
    gpu: 2,
    started: 11,
  });
  const chromeGpu = process({
    pid: 102,
    parent: 100,
    name: "Google Chrome Helper (GPU)",
    exe: "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Helpers/Google Chrome Helper (GPU).app/Contents/MacOS/Google Chrome Helper (GPU)",
    cpu: 1,
    memory: 100,
    gpu: 3,
    started: 12,
  });

  it("groups helpers under their application bundle", () => {
    expect(applicationBundle(chromeRenderer)).toBe(
      "/Applications/Google Chrome.app",
    );
    const groups = groupProcesses([chromeMain, chromeRenderer, chromeGpu]);
    expect(groups).toHaveLength(1);
    const [chrome] = groups;
    expect(chrome.label).toBe("Google Chrome");
    expect(chrome.kind).toBe("application");
    expect(chrome.count).toBe(3);
    expect(chrome.main.pid).toBe(100);
    expect(chrome.cpu).toBeCloseTo(11);
    expect(chrome.memory).toBe(600);
    expect(chrome.gpu).toBe(5);
  });

  it("keeps unrelated programs with the same name apart", () => {
    const first = process({ pid: 200, name: "node", exe: "/usr/bin/node" });
    const second = process({
      pid: 201,
      name: "node",
      exe: "/opt/tools/node",
    });
    expect(groupIdentity(first).id).not.toBe(groupIdentity(second).id);
    expect(groupProcesses([first, second])).toHaveLength(2);
  });

  it("does not group processes without an executable path by name", () => {
    const a = process({ pid: 300, name: "node", exe: null });
    const b = process({ pid: 301, name: "node", exe: null });
    const groups = groupProcesses([a, b]);
    expect(groups).toHaveLength(2);
    expect(groups.map((group) => group.kind)).toEqual(["process", "process"]);
  });

  it("reports how much of a group is protected", () => {
    const groups = groupProcesses([
      process({ pid: 400, name: "launchd", exe: "/sbin/launchd", started: 0 }),
      process({ pid: 401, name: "launchd", exe: "/sbin/launchd", started: 9 }),
    ]);
    expect(groups[0].protectedCount).toBe(1);
  });

  it("sorts groups by aggregate usage", () => {
    const groups = groupProcesses([
      chromeMain,
      chromeRenderer,
      process({
        pid: 500,
        name: "Editor",
        exe: "/Applications/Zed.app/Contents/MacOS/zed",
        cpu: 50,
        memory: 10,
      }),
    ]);
    expect(sortGroups(groups, "cpu", "desc")[0].label).toBe("Zed");
    expect(sortGroups(groups, "name", "asc")[0].label).toBe("Google Chrome");
  });
});

describe("polling targets", () => {
  it("uses one second for the active table and three when it is off screen", () => {
    expect(processIntervalMs(false, true)).toBe(1_000);
    expect(processIntervalMs(false, false)).toBe(3_000);
  });

  it("keeps efficiency mode slower than every visible target", () => {
    expect(processIntervalMs(true, true)).toBe(6_000);
    expect(processIntervalMs(true, false)).toBe(6_000);
  });
});
