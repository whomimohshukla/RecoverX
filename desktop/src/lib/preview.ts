/** Decode base64 payloads returned by `recovery.preview` without Node APIs. */
export function decodeBase64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let index = 0; index < binary.length; index += 1) {
    bytes[index] = binary.charCodeAt(index);
  }
  return bytes;
}

export function decodeBase64ToText(base64: string, maxBytes = 200_000): { text: string; clipped: boolean } {
  const bytes = decodeBase64ToBytes(base64);
  const slice = bytes.length > maxBytes ? bytes.subarray(0, maxBytes) : bytes;
  const text = new TextDecoder("utf-8", { fatal: false }).decode(slice);
  return { text, clipped: bytes.length > maxBytes };
}

export function formatHexPreview(base64: string, maxBytes = 512): string {
  const bytes = decodeBase64ToBytes(base64).subarray(0, maxBytes);
  const lines: string[] = [];
  for (let offset = 0; offset < bytes.length; offset += 16) {
    const chunk = bytes.subarray(offset, offset + 16);
    const hex = Array.from(chunk)
      .map((byte) => byte.toString(16).padStart(2, "0"))
      .join(" ")
      .padEnd(47, " ");
    const ascii = Array.from(chunk)
      .map((byte) => (byte >= 0x20 && byte <= 0x7e ? String.fromCharCode(byte) : "."))
      .join("");
    lines.push(`${offset.toString(16).padStart(8, "0")}  ${hex}  ${ascii}`);
  }
  return lines.join("\n");
}

export function previewDataUri(mimeType: string, dataBase64: string): string {
  return `data:${mimeType};base64,${dataBase64}`;
}
