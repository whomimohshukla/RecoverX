import { describe, expect, it } from "vitest";

import {
  decodeBase64ToBytes,
  decodeBase64ToText,
  formatHexPreview,
  previewDataUri
} from "../src/lib/preview";

describe("preview helpers", () => {
  it("decodes base64 bytes and UTF-8 text", () => {
    const text = "RecoverX preview ✓";
    const base64 = Buffer.from(text, "utf8").toString("base64");
    expect(new TextDecoder().decode(decodeBase64ToBytes(base64))).toBe(text);
    expect(decodeBase64ToText(base64)).toEqual({ text, clipped: false });
  });

  it("clips long text previews and reports clipping", () => {
    const base64 = Buffer.from("0123456789", "utf8").toString("base64");
    expect(decodeBase64ToText(base64, 4)).toEqual({ text: "0123", clipped: true });
  });

  it("formats a hex dump with offsets and ASCII", () => {
    const base64 = Buffer.from("Hello", "utf8").toString("base64");
    const hex = formatHexPreview(base64);
    expect(hex).toContain("00000000");
    expect(hex).toContain("48 65 6c 6c 6f");
    expect(hex.endsWith("Hello")).toBe(true);
    expect(previewDataUri("image/png", base64)).toBe(`data:image/png;base64,${base64}`);
  });
});
