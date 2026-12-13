import { fragment } from './shader';

const vertex = `#version 300 es
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.);
  gl_Position = vec4(p, 0., 1.);
}`;

function compile(gl: WebGL2RenderingContext, vertex: string, fragment: string) {
  const program = gl.createProgram();
  if (!program) return null;
  for (const [type, source] of [
    [gl.VERTEX_SHADER, vertex],
    [gl.FRAGMENT_SHADER, fragment],
  ] as const) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, source);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
    gl.deleteShader(shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    console.warn('Database shader unavailable', gl.getProgramInfoLog(program));
    gl.deleteProgram(program);
    return null;
  }
  return program;
}

export function makeRenderer(canvas: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', {
    antialias: false,
    depth: false,
    powerPreference: 'low-power',
  });
  if (!gl) return null;
  const program = compile(gl, vertex, fragment);
  if (!program) return null;
  gl.useProgram(program);
  const uniforms = ['size', 'time', 'spin', 'pitch', 'roll', 'spread', 'reveal', 'selected'].map(
    (name) => gl.getUniformLocation(program, name),
  );
  const draw = (
    size: number,
    time: number,
    spin: number,
    pitch: number,
    roll: number,
    spread: number,
    reveal = 0,
    selected = 0,
  ) => {
    const values = [size, time, spin, pitch, roll, spread, reveal, selected];
    gl.viewport(0, 0, canvas.width, canvas.height);
    uniforms.forEach((location, i) => gl.uniform1f(location, values[i]!));
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
  return {
    draw,
    dispose: () => {
      gl.useProgram(null);
      gl.deleteProgram(program);
    },
  };
}
