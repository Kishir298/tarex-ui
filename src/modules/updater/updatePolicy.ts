// Pure update-notification policy: which builds may be offered, when a popup
// may appear again after the user dismissed it, and nothing else.

export const POSTPONE_MS = 24 * 60 * 60 * 1000;

export type UpdateReminder = {
  skippedVersion: string | null;
  postponedUntil: number | null;
};

export const NO_REMINDER: UpdateReminder = {
  skippedVersion: null,
  postponedUntil: null,
};

export type OfferInput = {
  installedVersion: string;
  candidateVersion: string;
  reminder: UpdateReminder;
  now: number;
};

function parseCore(version: string): number[] | null {
  const core = version.trim().replace(/^v/i, "").split(/[-+]/)[0];
  if (!core) return null;
  const parts = core.split(".");
  if (parts.length === 0 || parts.length > 4) return null;
  const nums: number[] = [];
  for (const part of parts) {
    if (!/^\d+$/.test(part)) return null;
    nums.push(Number(part));
  }
  while (nums.length < 3) nums.push(0);
  return nums;
}

// Negative when a < b, zero when equal, positive when a > b. An unparsable
// version never counts as newer, so a malformed release cannot prompt a popup.
export function compareVersions(a: string, b: string): number {
  const left = parseCore(a);
  const right = parseCore(b);
  if (!left || !right) return 0;
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const diff = (left[i] ?? 0) - (right[i] ?? 0);
    if (diff !== 0) return diff;
  }
  return 0;
}

// Stable releases only: a pre-release tag ("1.2.3-beta.1") must never be
// offered as a stable update.
export function isStableVersion(version: string): boolean {
  const core = version.trim().replace(/^v/i, "").split("+")[0];
  return parseCore(core) !== null && !core.includes("-");
}

export function shouldOfferUpdate({
  installedVersion,
  candidateVersion,
  reminder,
  now,
}: OfferInput): boolean {
  if (!isStableVersion(candidateVersion)) return false;
  if (!isStableVersion(installedVersion)) return false;
  if (compareVersions(candidateVersion, installedVersion) <= 0) return false;
  if (reminder.skippedVersion === candidateVersion) return false;
  return reminder.postponedUntil === null || now >= reminder.postponedUntil;
}

export function postpone(now: number, durationMs = POSTPONE_MS): UpdateReminder {
  return { skippedVersion: null, postponedUntil: now + durationMs };
}

export function skip(version: string): UpdateReminder {
  return { skippedVersion: version, postponedUntil: null };
}

export function parseReminder(raw: string | null): UpdateReminder {
  if (!raw) return NO_REMINDER;
  try {
    const value = JSON.parse(raw) as Partial<UpdateReminder> | null;
    if (!value || typeof value !== "object") return NO_REMINDER;
    const skippedVersion =
      typeof value.skippedVersion === "string" ? value.skippedVersion : null;
    const postponedUntil =
      typeof value.postponedUntil === "number" &&
      Number.isFinite(value.postponedUntil)
        ? value.postponedUntil
        : null;
    return { skippedVersion, postponedUntil };
  } catch {
    return NO_REMINDER;
  }
}
