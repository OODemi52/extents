import type { DisplayScope, GamutScope } from "@/types/inspection";

const utf8 = new TextDecoder();
let binaryTransport = true;

export function canPackScopes() {
  return binaryTransport;
}

type Packet<T> = T | ArrayBuffer | ArrayBufferView | number[] | null;

function normalize<T>(packet: Packet<T>): T | ArrayBuffer | null {
  // Tauri's macOS postMessage fallback represents binary responses as byte arrays.
  if (Array.isArray(packet)) {
    // This WebView has switched to JSON-only postMessage for the session.
    binaryTransport = false;
    return Uint8Array.from(packet).buffer;
  }
  if (ArrayBuffer.isView(packet)) {
    const { buffer, byteOffset, byteLength } = packet;
    if (
      buffer instanceof ArrayBuffer &&
      byteOffset === 0 &&
      byteLength === buffer.byteLength
    )
      return buffer;
    return new Uint8Array(buffer, byteOffset, byteLength).slice().buffer;
  }
  return packet;
}

function header<T>(packet: ArrayBuffer): { scope: T; start: number } {
  const metaSize = new DataView(packet).getUint32(0, true);
  const start = 4 + Math.ceil(metaSize / 4) * 4;
  if (start > packet.byteLength) throw new Error("Incomplete scope metadata");
  const json = utf8.decode(new Uint8Array(packet, 4, metaSize));
  return { scope: JSON.parse(json), start };
}

export function decodeDisplayScope(
  received: Packet<DisplayScope>,
): DisplayScope | null {
  const packet = normalize(received);
  if (!(packet instanceof ArrayBuffer)) return packet;
  const { scope, start } = header<DisplayScope>(packet);
  const planes =
    scope.kind === "histogram" || scope.kind === "waveform" ? 4 : 1;
  const cells = scope.binWidth * scope.binHeight * planes;
  const length = packet.byteLength - start;
  if (length === cells * 2) scope.counts = new Uint16Array(packet, start);
  else if (length === cells * 4) scope.counts = new Uint32Array(packet, start);
  else throw new Error("Incomplete scope counts");
  return scope;
}

export function decodeGamutScope(
  received: Packet<GamutScope>,
): GamutScope | null {
  const packet = normalize(received);
  if (!(packet instanceof ArrayBuffer)) return packet;
  const { scope, start } = header<GamutScope>(packet);
  const data = new Float32Array(packet, start);
  if (data.length % 7 || data.length > 7 * scope.gridWidth * scope.gridHeight) {
    throw new Error("Incomplete gamut scope samples");
  }
  const samples = scope.samples;
  for (let i = 0; i < data.length; i += 7) {
    samples.push([
      data[i],
      data[i + 1],
      data[i + 2],
      data[i + 3],
      data[i + 4],
      data[i + 5],
      data[i + 6],
    ]);
  }
  return scope;
}
