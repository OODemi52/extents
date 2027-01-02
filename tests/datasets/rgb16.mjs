const width = 320;
const height = 160;
const white = 65535;
const gray = (level) => [level, level, level];

// Four distinct corners expose flips. The inner patches straddle the
// 8-bit endpoints above and differ by a single 16-bit code below.
const top = [
  [white, 0, 0],
  [white, 0, 0],
  gray(0),
  gray(257),
  gray(white - 257),
  gray(white),
  [0, white, 0],
  [0, white, 0],
];
const bottom = [[0, 0, white], gray(32768), gray(32769), [white, white, 0]];

function pixel(x, y) {
  if (y < 40) return top[Math.floor(x / 40)];
  if (y < 80) return gray(Math.round((x * white) / (width - 1)));
  if (y < 120) return gray(x % 2 === 0 ? 32 * 257 : 223 * 257);
  return bottom[Math.floor(x / 80)];
}

// Classic little-endian TIFF with a single uncompressed, interleaved strip.
// Keep all values explicit so no encoder version or timestamp changes the bytes.
export function rgb16Tiff() {
  const short = 3;
  const long = 4;
  const rational = 5;
  const strip = 8;
  const stripBytes = width * height * 6;
  const bits = strip + stripBytes;
  const dpi = bits + 6;
  const directory = dpi + 8;
  const entries = [
    [256, long, 1, width],
    [257, long, 1, height],
    [258, short, 3, bits],
    [259, short, 1, 1], // No compression
    [262, short, 1, 2], // RGB
    [273, long, 1, strip],
    [274, short, 1, 1], // Top left
    [277, short, 1, 3], // Samples per pixel
    [278, long, 1, height],
    [279, long, 1, stripBytes],
    [282, rational, 1, dpi],
    [283, rational, 1, dpi],
    [284, short, 1, 1], // Chunky
    [296, short, 1, 2], // Inches
  ];

  // The last four zero bytes terminate the directory chain.
  const bytes = Buffer.alloc(directory + 2 + entries.length * 12 + 4);
  bytes.write("II");
  bytes.writeUInt16LE(42, 2);
  bytes.writeUInt32LE(directory, 4);
  let offset = strip;
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      for (const sample of pixel(x, y)) {
        offset = bytes.writeUInt16LE(sample, offset);
      }
    }
  }
  for (const channel of [0, 1, 2]) bytes.writeUInt16LE(16, bits + channel * 2);
  bytes.writeUInt32LE(72, dpi);
  bytes.writeUInt32LE(1, dpi + 4);
  bytes.writeUInt16LE(entries.length, directory);
  for (const [index, [tag, type, count, value]] of entries.entries()) {
    const start = directory + 2 + index * 12;
    bytes.writeUInt16LE(tag, start);
    bytes.writeUInt16LE(type, start + 2);
    bytes.writeUInt32LE(count, start + 4);
    // A single SHORT occupies the low two bytes of this little-endian slot.
    bytes.writeUInt32LE(value, start + 8);
  }
  return bytes;
}
