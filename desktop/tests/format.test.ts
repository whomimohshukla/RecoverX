import { describe, expect, it } from "vitest";

import { formatBytes, formatCompactBytes, formatCount, formatMountPoint, joinOrDash } from "../src/lib/format";

describe("format helpers", () => {
  it("formats binary byte sizes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(-10)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1023 B");
    expect(formatBytes(1024)).toBe("1 KiB");
    expect(formatBytes(1536)).toBe("2 KiB");
    expect(formatBytes(1024 ** 3)).toBe("1.00 GiB");
    expect(formatBytes(512_110_190_592)).toBe("477 GiB");
  });

  it("formats compact sizes for dense cards", () => {
    expect(formatCompactBytes(1024 * 1024)).toBe("1 MiB");
    expect(formatCompactBytes(1_536 * 1024)).toBe("1.5 MiB");
  });

  it("handles singular and plural counts", () => {
    expect(formatCount(1, "drive")).toBe("1 drive");
    expect(formatCount(3, "drive")).toBe("3 drives");
    expect(formatCount(2, "entry", "entries")).toBe("2 entries");
  });

  it("normalizes mount points and empty lists", () => {
    expect(formatMountPoint("/")).toBe("/");
    expect(formatMountPoint("/boot/efi/")).toBe("/boot/efi");
    expect(joinOrDash([])).toBe("—");
    expect(joinOrDash(["C:\\"])).toBe("C:\\");
  });
});
