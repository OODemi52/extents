import { crc32, deflateSync } from "node:zlib";

function chunk(type, data) {
  const bytes = Buffer.alloc(data.length + 12);
  bytes.writeUInt32BE(data.length);
  bytes.write(type, 4, "ascii");
  data.copy(bytes, 8);
  bytes.writeUInt32BE(crc32(bytes.subarray(4, -4)), bytes.length - 4);
  return bytes;
}

// Straight alpha. Hidden magenta detects lost transparency, half-black
// distinguishes compositing on white from ignoring the alpha channel.
const patches = [
  [
    [255, 0, 0, 255],
    [255, 0, 255, 0],
    [0, 255, 0, 255],
  ],
  [
    [0, 0, 255, 255],
    [0, 0, 0, 128],
    [255, 255, 0, 255],
  ],
];

export function rgba8Png() {
  const width = 48;
  const height = 32;
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width);
  header.writeUInt32BE(height, 4);
  header[8] = 8;
  header[9] = 6; // RGBA

  // One unfiltered scanline per row and a single stored DEFLATE block.
  const stride = 1 + width * 4;
  const rows = Buffer.alloc(height * stride);
  for (let y = 0; y < height; y++) {
    const row = patches[Math.floor(y / 16)];
    for (let x = 0; x < width; x++) {
      rows.set(row[Math.floor(x / 16)], y * stride + 1 + x * 4);
    }
  }
  return Buffer.concat([
    Buffer.from("89504e470d0a1a0a", "hex"),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(rows, { level: 0 })),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
