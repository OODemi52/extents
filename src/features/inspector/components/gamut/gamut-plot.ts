import type { GamutSample } from "@/types/inspection";

export type GamutStage = "adjusted" | "display";
export type GamutView = { yaw: number; tilt: number };
export const DEFAULT_GAMUT_VIEW: GamutView = { yaw: 38, tilt: 24 };
type RGB = [number, number, number];
type Point = {
  rgb: RGB;
  color: string;
  alpha: number;
  below: boolean;
  above: boolean;
};

export type GamutPlot = {
  points: Point[];
  below: number;
  above: number;
  minimum: number;
  maximum: number;
};

const NEGATIVE = "#ed95c3";
const ABOVE_WHITE = "#f5be79";
const AXIS_TAIL = 0.23;
// The six-decimal Rec.2020 conversion and its inverse can shift a pure sRGB primary by ~1e-6.
// Apply this tolerance only to flags. The plot and channel extrema use the signed measurements.
const MATRIX_ROUNDOFF = 0.000002;
const CUBE: RGB[] = [
  [0, 0, 0],
  [1, 0, 0],
  [0, 1, 0],
  [1, 1, 0],
  [0, 0, 1],
  [1, 0, 1],
  [0, 1, 1],
  [1, 1, 1],
];

// Preserve the linear unit cube; compress each exterior tail monotonically.
function axisCoordinate(value: number) {
  if (value < 0) return (AXIS_TAIL * value) / (AXIS_TAIL - value);
  if (value > 1) return 1 + (AXIS_TAIL * (value - 1)) / (AXIS_TAIL + value - 1);

  return value;
}

function encodeChannel(value: number) {
  const encoded =
    value <= 0.0031308 ? 12.92 * value : 1.055 * value ** (1 / 2.4) - 0.055;

  return Math.round(255 * encoded);
}

export function makeGamutPlot(
  samples: GamutSample[],
  stage: GamutStage,
): GamutPlot {
  const plot: GamutPlot = {
    points: [],
    below: 0,
    above: 0,
    minimum: Infinity,
    maximum: -Infinity,
  };

  for (const sample of samples) {
    const [r, g, b] =
      stage === "adjusted" ? sample : [sample[3], sample[4], sample[5]];
    const low = Math.min(r, g, b);
    const high = Math.max(r, g, b);
    const alpha = sample[6];

    if (
      !Number.isFinite(low) ||
      !Number.isFinite(high) ||
      !Number.isFinite(alpha) ||
      alpha <= 0
    )
      continue;
    const below =
      low < -MATRIX_ROUNDOFF * Math.max(1, Math.abs(low), Math.abs(high));
    const above = high > 1 + MATRIX_ROUNDOFF;

    plot.below += Number(below);
    plot.above += Number(above);
    plot.minimum = Math.min(plot.minimum, low);
    plot.maximum = Math.max(plot.maximum, high);
    const color = below
      ? NEGATIVE
      : above
        ? ABOVE_WHITE
        : `rgb(${encodeChannel(r)},${encodeChannel(g)},${encodeChannel(b)})`;

    plot.points.push({
      rgb: [axisCoordinate(r), axisCoordinate(g), axisCoordinate(b)],
      color,
      alpha: Math.min(alpha, 1),
      below,
      above,
    });
  }

  return plot;
}

export function drawGamutPlot(
  canvas: HTMLCanvasElement,
  plot: GamutPlot,
  view: GamutView,
  wireframe: boolean,
  zoom: number,
) {
  const context = canvas.getContext("2d");
  const { width, height } = canvas.getBoundingClientRect();

  if (!context || width < 1 || height < 1) return;
  const dpr = window.devicePixelRatio || 1;

  if (canvas.width !== Math.round(width * dpr))
    canvas.width = Math.round(width * dpr);
  if (canvas.height !== Math.round(height * dpr))
    canvas.height = Math.round(height * dpr);
  context.setTransform(dpr, 0, 0, dpr, 0, 0);
  context.clearRect(0, 0, width, height);

  const yaw = (view.yaw * Math.PI) / 180;
  const tilt = (view.tilt * Math.PI) / 180;
  const cy = Math.cos(yaw),
    sy = Math.sin(yaw);
  const ct = Math.cos(tilt),
    st = Math.sin(tilt);

  function project([r, g, b]: RGB) {
    const depth = r * sy + b * cy;

    return {
      x: r * cy - b * sy,
      y: st * depth - ct * g,
      z: ct * depth + st * g,
    };
  }

  const corners = CUBE.map(project);
  const points = plot.points.map((point) => ({ ...project(point.rgb), point }));
  // Orbit the unit-cube center. Its enclosing sphere includes both compressed
  // tails at every angle, so neither edits nor rotation change the zoom.
  const midpoint = project([0.5, 0.5, 0.5]);
  const diameter = Math.sqrt(3) * (1 + 2 * AXIS_TAIL);
  const scale = (zoom * Math.min(width - 34, height - 28)) / diameter;
  const screenX = (x: number) => width / 2 + scale * (x - midpoint.x);
  const screenY = (y: number) => height / 2 + scale * (y - midpoint.y);

  function edge(from: number, to: number, color: string) {
    const a = corners[from],
      b = corners[to];

    context!.strokeStyle = color;
    context!.beginPath();
    context!.moveTo(screenX(a.x), screenY(a.y));
    context!.lineTo(screenX(b.x), screenY(b.y));
    context!.stroke();
  }

  context.lineWidth = 1;
  for (const bit of [1, 2, 4]) {
    for (let i = 1; i < 8; i++) {
      if ((i & bit) !== 0) continue;
      const to = i + bit;
      const front = (corners[i].z + corners[to].z) / 2 > midpoint.z;

      if (wireframe) edge(i, to, front ? "#787b83" : "#454950");
    }
  }
  const red = "#eb9492",
    green = "#99cf9e",
    blue = "#97b0ed";

  if (wireframe) {
    edge(0, 1, red);
    edge(0, 2, green);
    edge(0, 4, blue);
  }

  points.sort((a, b) => a.z - b.z);
  for (const { x, y, point } of points) {
    const px = screenX(x),
      py = screenY(y);
    const radius = point.below || point.above ? 1.6 : 1.15;

    context.globalAlpha = 0.85 * point.alpha;
    if (point.below && point.above) {
      context.fillStyle = ABOVE_WHITE;
      context.fillRect(px - 2.2, py - 2.2, 4.4, 4.4);
    }
    context.fillStyle = point.color;
    context.fillRect(px - radius, py - radius, radius * 2, radius * 2);
  }
  context.globalAlpha = 1;
  context.font = "600 10px -apple-system, BlinkMacSystemFont, sans-serif";
  context.lineWidth = 3;
  context.strokeStyle = "#18191c";
  context.lineJoin = "round";
  context.textBaseline = "middle";
  const labels: [number, string, string][] = [
    [0, "0", "#bcc0c6"],
    [7, "1,1,1", "#e3e4e7"],
    [1, "R", red],
    [2, "G", green],
    [4, "B", blue],
  ];

  for (const [index, label, color] of labels) {
    const { x, y } = corners[index];
    const dx = x - midpoint.x,
      dy = y - midpoint.y;
    const length = Math.max(0.01, Math.hypot(dx, dy));

    context.textAlign = dx > 0.13 ? "left" : dx < -0.13 ? "right" : "center";
    const px = screenX(x) + (6 * dx) / length;
    const py = screenY(y) + (8 * dy) / length;

    context.strokeText(label, px, py);
    context.fillStyle = color;
    context.fillText(label, px, py);
  }
}
