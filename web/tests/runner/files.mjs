const text = new TextEncoder();
const decoder = new TextDecoder();

export class Bytes extends Uint8Array {
  toString(encoding = "utf8") {
    return encoding === "base64" ? toBase64(this) : decoder.decode(this);
  }
  equals(other) {
    return this.length === other.length && this.every((byte, index) => byte === other[index]);
  }
}

export function toBase64(value) {
  const bytes = typeof value === "string" ? text.encode(value) : value;
  let binary = "";
  for (let start = 0; start < bytes.length; start += 8192) {
    binary += String.fromCharCode(...bytes.subarray(start, start + 8192));
  }
  return btoa(binary);
}

export function fromBase64(value) {
  return Bytes.from(atob(value), character => character.charCodeAt(0));
}

export const Buffer = {
  from(value, encoding) {
    if (typeof value !== "string") return Bytes.from(value);
    return encoding === "base64" ? fromBase64(value) : Bytes.from(text.encode(value));
  },
  byteLength(value) { return text.encode(value).length; },
};

export async function readFile(url, encoding) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`Fixture read failed (${response.status}): ${url}`);
  return encoding ? response.text() : new Bytes(await response.arrayBuffer());
}

export async function writeFile(path, body) {
  const relative = path.split("/").map(encodeURIComponent).join("/");
  const response = await fetch(`/__browser-tests/output/${relative}`, { method: "POST", body });
  if (!response.ok) throw new Error(`Artifact write failed (${response.status}): ${path}`);
}
