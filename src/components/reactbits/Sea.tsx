// "Gradient Waves" from React Bits (reactbits.dev, MIT + Commons Clause), cut down to a
// sea seen from the shore: no pointer or intro, drawn at half size and 30 frames a second.
import { useEffect, useRef } from "react";

const VERTEX = `#version 300 es
in vec2 p; void main() { gl_Position = vec4(p, 0.0, 1.0); }`;
const FRAGMENT = `#version 300 es
precision highp float;
uniform vec2 uSize; uniform float uTime; uniform vec3 uHorizon, uWave, uCrest; uniform float uSunX;
out vec4 color;
const float AMP = 1.7;
vec3 surface(vec2 xy) {
  vec2 freq = vec2(0.086, 0.18);
  vec4 tc = vec4(uTime / 0.13, uTime / 0.81, uTime / 0.2, uTime / 0.71);
  float a = xy.x + tc.x, sp = (xy.y + a) / 20.0 + tc.y;
  float bend = 1.75 * cos(sp), mx = a + 35.0 * sin(sp);
  float cp = xy.x / 23.0 + tc.w, my = xy.y - tc.z + 20.0 * cos(cp), twist = -0.87 * sin(cp);
  float cx = cos(mx * freq.x), cy = cos(my * freq.y);
  return vec3((sin(mx * freq.x) + sin(my * freq.y)) * AMP + 5.5,
    AMP * (freq.x * cx * (1.0 + bend) + freq.y * cy * twist), AMP * (freq.x * cx * bend + freq.y * cy));
}
void main() {
  vec2 uv = gl_FragCoord.xy / uSize; // the top edge is the horizon
  float aspect = uSize.x / uSize.y;
  vec3 dir = normalize(vec3(1.0, (uv.x - 0.5) * aspect * 0.62, -0.015 - (1.0 - uv.y) * 0.62));
  vec3 cam = vec3(0.0, 0.0, 30.0);
  float dist = 24.5 / -dir.z;
  for (int i = 0; i < 5; i++) dist += 0.7 * (cam.z + dist * dir.z - surface(cam.xy + dist * dir.xy).x) / max(0.2, -dir.z);
  dist = clamp(dist, 1.0, 1700.0);
  vec3 f = surface(cam.xy + dist * dir.xy);
  float haze = 1.0 - exp(-dist / 170.0);
  vec3 n = normalize(vec3(-f.yz * 2.2 * (1.0 - haze * 0.8), 1.0));
  float crest = clamp((f.x - 5.5) / (2.0 * AMP) * 0.5 + 0.5, 0.0, 1.0);
  vec3 toSun = normalize(vec3(1.0, (uSunX - 0.5) * aspect * 0.62, 0.16));
  vec3 body = mix(uWave, uCrest, smoothstep(0.55, 1.0, crest) * 0.28);
  float light = clamp(dot(n, toSun) * 0.5 + 0.55, 0.0, 1.0);
  // The road of light under the sun.
  float road = pow(clamp(dot(n, normalize(toSun - dir)), 0.0, 1.0), 26.0) * exp(-pow((uv.x - uSunX) * aspect / 0.34, 2.0));
  vec3 c = mix(body * (0.45 + 0.75 * light), uHorizon, haze * 0.8) + uCrest * road * 1.1;
  color = vec4(clamp(c, 0.0, 1.0), 1.0);
}`;

const rgb = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255) as [number, number, number];

export default function Sea({ horizon, wave, crest, sunX, paused }: { horizon: string; wave: string; crest: string; sunX: number; paused: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const live = useRef({ horizon, wave, crest, sunX, paused, wake: () => {} });
  Object.assign(live.current, { horizon, wave, crest, sunX, paused });
  useEffect(() => live.current.wake(), [horizon, wave, crest, sunX, paused]);

  useEffect(() => {
    const el = canvas.current;
    const gl = el?.getContext("webgl2", { alpha: false, antialias: false, depth: false, powerPreference: "low-power" });
    if (!el || !gl) return;
    const program = gl.createProgram()!;
    for (const [type, source] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, FRAGMENT]] as const) {
      const shader = gl.createShader(type)!;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    // The painted sea under the canvas stays when the shader cannot run.
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;
    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const at = gl.getAttribLocation(program, "p");
    gl.enableVertexAttribArray(at);
    gl.vertexAttribPointer(at, 2, gl.FLOAT, false, 0, 0);
    const [size, time, uHorizon, uWave, uCrest, uSunX] = ["uSize", "uTime", "uHorizon", "uWave", "uCrest", "uSunX"].map((name) => gl.getUniformLocation(program, name));

    let frame = 0;
    let last = 0;
    let clock = 40;
    const draw = (now: number) => {
      frame = 0;
      const s = live.current;
      if (now - last >= 31 || s.paused) {
        clock += Math.min(0.1, (now - last) / 1000) * 0.16;
        last = now;
        gl.viewport(0, 0, el.width, el.height);
        gl.uniform2f(size, el.width, el.height);
        gl.uniform1f(time, clock);
        gl.uniform3fv(uHorizon, rgb(s.horizon));
        gl.uniform3fv(uWave, rgb(s.wave));
        gl.uniform3fv(uCrest, rgb(s.crest));
        gl.uniform1f(uSunX, s.sunX);
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        el.dataset.ready = "true";
      }
      if (!s.paused) frame = requestAnimationFrame(draw);
    };
    const wake = (live.current.wake = () => { if (!frame) frame = requestAnimationFrame(draw); });
    const fit = new ResizeObserver(() => {
      el.width = Math.max(1, Math.round(el.clientWidth / 2));
      el.height = Math.max(1, Math.round(el.clientHeight / 2));
      wake();
    });
    fit.observe(el);
    return () => {
      fit.disconnect();
      cancelAnimationFrame(frame);
      live.current.wake = () => {};
    };
  }, []);
  return <canvas ref={canvas} className="rb-sea" aria-hidden="true" />;
}
