// The original histogram paints luma, then red, green and blue, using source-over.
export const HISTOGRAM_TRACES = [
  { channel: 3, fill: [226, 232, 240, 0.15], stroke: [241, 245, 249, 0.9] },
  { channel: 0, fill: [248, 113, 113, 0.15], stroke: [248, 113, 113, 0.75] },
  { channel: 1, fill: [74, 222, 128, 0.15], stroke: [74, 222, 128, 0.75] },
  { channel: 2, fill: [30, 64, 175, 0.2], stroke: [37, 99, 235, 0.8] },
] as const;

// 0.4 units in the original 100 × 100 histogram view box.
export const HISTOGRAM_STROKE_WIDTH = 0.004;

const VERTEX = `#version 300 es
void main() {
  vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAGMENT = `#version 300 es
precision highp float;
precision highp sampler2D;
uniform sampler2D bins;
uniform vec2 size;
uniform float dpr;
uniform vec4 fills[4];
uniform vec4 strokes[4];
out vec4 pixel;

void main() {
  vec3 base = vec3(23., 24., 27.) / 255.;
  vec2 inset = vec2(3.) * dpr;
  vec2 plot = size - 2. * inset;
  vec2 p = (gl_FragCoord.xy - inset) / plot;
  pixel = vec4(base, 1.);
  if (any(lessThan(p, vec2(0.))) || any(greaterThan(p, vec2(1.)))) return;

  int segments = textureSize(bins, 0).x - 1;
  float interval = 1. / float(segments);
  float position = p.x * float(segments);
  int bin = min(int(floor(position)), segments - 1);
  vec4 a = texelFetch(bins, ivec2(bin, 0), 0);
  vec4 b = texelFetch(bins, ivec2(bin + 1, 0), 0);
  vec4 height = mix(a, b, position - float(bin));
  vec4 fillWidth = abs(b - a) * float(segments) / plot.x + 1. / plot.y;
  vec4 fill = clamp(.5 + (height - p.y) / fillWidth, 0., 1.);

  // Measure distance to the connected line segments so steep endpoint spikes
  // get the same fine outline as a horizontal trace. Plot coordinates follow the SVG view box.
  const float radius = ${HISTOGRAM_STROKE_WIDTH / 2};
  float reach = radius + 1. / plot.x;
  int first = max(0, int(floor((p.x - reach) * float(segments))));
  int last = min(segments - 1, int(floor((p.x + reach) * float(segments))));
  vec4 outline = vec4(0.);
  for (int i = first; i <= last; ++i) {
    vec4 low = texelFetch(bins, ivec2(i, 0), 0);
    vec4 rise = texelFetch(bins, ivec2(i + 1, 0), 0) - low;
    float dx = p.x - float(i) * interval;
    vec4 dy = p.y - low;
    vec4 lengthSq = interval * interval + rise * rise;
    vec4 t = clamp((dx * interval + dy * rise) / lengthSq, 0., 1.);
    vec4 ex = dx - t * interval;
    vec4 ey = dy - t * rise;
    vec4 distance = sqrt(ex * ex + ey * ey);
    vec4 footprint = (abs(rise) / plot.x + interval / plot.y) * inversesqrt(lengthSq);
    vec4 outer = clamp(.5 + (radius - distance) / footprint, 0., 1.);
    vec4 inner = clamp(.5 - (radius + distance) / footprint, 0., 1.);
    outline = max(outline, outer - inner);
  }

  const int order[4] = int[4](3, 0, 1, 2);
  for (int i = 0; i < 4; ++i) {
    int channel = order[i];
    base = mix(base, fills[i].rgb, fills[i].a * fill[channel]);
    base = mix(base, strokes[i].rgb, strokes[i].a * outline[channel]);
  }
  pixel = vec4(base, 1.);
}`;

function compile(gl: WebGL2RenderingContext, type: number, source: string) {
  const shader = gl.createShader(type);

  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (gl.getShaderParameter(shader, gl.COMPILE_STATUS)) return shader;
  gl.deleteShader(shader);

  return null;
}

export function createHistogramRenderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext("webgl2", {
    alpha: false,
    antialias: false,
    depth: false,
    stencil: false,
    preserveDrawingBuffer: true,
  });

  if (!gl) return null;
  const vertex = compile(gl, gl.VERTEX_SHADER, VERTEX);
  const fragment = compile(gl, gl.FRAGMENT_SHADER, FRAGMENT);
  const program = gl.createProgram();
  const texture = gl.createTexture();
  const dispose = () => {
    gl.deleteTexture(texture);
    gl.deleteProgram(program);
    // Strict Mode reuses the element after an effect cleanup. Release only detached surfaces.
    queueMicrotask(() => {
      if (!canvas.isConnected)
        gl.getExtension("WEBGL_lose_context")?.loseContext();
    });
  };

  if (vertex && fragment && program) {
    gl.attachShader(program, vertex);
    gl.attachShader(program, fragment);
    gl.linkProgram(program);
  }
  gl.deleteShader(vertex);
  gl.deleteShader(fragment);
  if (
    !program ||
    !texture ||
    !gl.getProgramParameter(program, gl.LINK_STATUS)
  ) {
    dispose();

    return null;
  }

  gl.useProgram(program);
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  const size = gl.getUniformLocation(program, "size");
  const ratio = gl.getUniformLocation(program, "dpr");

  for (const name of ["fill", "stroke"] as const) {
    const palette = HISTOGRAM_TRACES.flatMap((trace) =>
      trace[name].map((v, i) => (i < 3 ? v / 255 : v)),
    );

    gl.uniform4fv(gl.getUniformLocation(program, name + "s[0]"), palette);
  }
  let previous: Float32Array | undefined;

  return {
    draw(bins: Float32Array, dpr: number) {
      if (previous !== bins) {
        gl.texImage2D(
          gl.TEXTURE_2D,
          0,
          gl.RGBA32F,
          bins.length / 4,
          1,
          0,
          gl.RGBA,
          gl.FLOAT,
          bins,
        );
        previous = bins;
      }
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(size, canvas.width, canvas.height);
      gl.uniform1f(ratio, dpr);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose,
  };
}
