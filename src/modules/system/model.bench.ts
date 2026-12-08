import { bench, describe } from "vitest";
import {
  filterProcesses,
  groupProcesses,
  sortGroups,
  sortProcesses,
  type ProcessInfo,
} from "./model";

/**
 * Reproduces the per-sample frontend work for a large machine: the flat sort the
 * table used before grouping, and the grouped pipeline that replaced it.
 *
 * Run with: pnpm exec vitest bench src/modules/system/model.bench.ts --run
 */
function machine(processCount: number): ProcessInfo[] {
  const processes: ProcessInfo[] = [];
  const applicationCount = Math.ceil(processCount / 10);
  for (let app = 0; app < applicationCount; app += 1) {
    const helpers = app === 0 ? 10 : 5;
    for (let helper = 0; helper < helpers; helper += 1) {
      const pid = processes.length + 100;
      processes.push({
        pid,
        parent: helper === 0 ? 1 : pid - helper,
        name: helper === 0 ? `App ${app}` : `App ${app} Helper`,
        exe: `/Applications/App ${app}.app/Contents/MacOS/${
          helper === 0 ? "App" : `Helper ${helper}`
        }`,
        cpu: (pid % 17) / 4,
        memory: (pid % 400) * 1_048_576,
        virtualMemory: (pid % 400) * 4_194_304,
        gpu: helper % 3 === 0 ? null : (pid % 7) / 2,
        status: helper % 5 === 0 ? "Sleeping" : "Running",
        user: "user",
        started: pid,
        runTime: pid * 3,
      });
      if (processes.length >= processCount) return processes;
    }
  }
  return processes;
}

const PROCESSES = machine(600);

describe("task manager process table", () => {
  bench("flat sort, 600 processes", () => {
    void sortProcesses(PROCESSES, "cpu", "desc");
  });

  bench("filter, group and sort, 600 processes", () => {
    const filtered = filterProcesses(PROCESSES, "", "all");
    void sortGroups(groupProcesses(filtered), "cpu", "desc");
  });

  bench("group only, 600 processes", () => {
    void groupProcesses(PROCESSES);
  });
});
