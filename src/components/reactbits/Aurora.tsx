// Adapted from React Bits "Aurora" (MIT, reactbits.dev) — TypeScript, pause-aware, intensity prop.
import { useEffect, useRef } from "react";
import { Renderer, Program, Mesh, Color, Triangle } from "ogl";

const VERT = `#version 300 es
in vec2 position;
void main() { gl_Position = vec4(position, 0.0, 1.0); }`;

const FRAG = `#version 300 es
precision highp float;
uniform float uTime;
uniform float uAmplitude;
uniform vec3 uColorStops[3];
uniform vec2 uResolution;
uniform float uBlend;
out vec4 fragColor;

vec3 permute(vec3 x) { return mod(((x * 34.0) + 1.0) * x, 289.0); }
float snoise(vec2 v){
  const vec4 C = vec4(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
  vec2 i  = floor(v + dot(v, C.yy));
  vec2 x0 = v - i + dot(i, C.xx);
  vec2 i1 = (x0.x > x0.y) ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
  vec4 x12 = x0.xyxy + C.xxzz;
  x12.xy -= i1;
  i = mod(i, 289.0);
  vec3 p = permute(permute(i.y + vec3(0.0, i1.y, 1.0)) + i.x + vec3(0.0, i1.x, 1.0));
  vec3 m = max(0.5 - vec3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);
  m = m * m; m = m * m;
  vec3 x = 2.0 * fract(p * C.www) - 1.0;
  vec3 h = abs(x) - 0.5;
  vec3 ox = floor(x + 0.5);
  vec3 a0 = x - ox;
  m *= 1.79284291400159 - 0.85373472095314 * (a0*a0 + h*h);
  vec3 g;
  g.x  = a0.x  * x0.x  + h.x  * x0.y;
  g.yz = a0.yz * x12.xz + h.yz * x12.yw;
  return 130.0 * dot(m, g);
}
struct ColorStop { vec3 color; float position; };
#define COLOR_RAMP(colors, factor, finalColor) { \
  int index = 0; \
  for (int i = 0; i < 2; i++) { \
     ColorStop currentColor = colors[i]; \
     bool isInBetween = currentColor.position <= factor; \
     index = int(mix(float(index), float(i), float(isInBetween))); \
  } \
  ColorStop currentColor = colors[index]; \
  ColorStop nextColor = colors[index + 1]; \
  float range = nextColor.position - currentColor.position; \
  float lerpFactor = (factor - currentColor.position) / range; \
  finalColor = mix(currentColor.color, nextColor.color, lerpFactor); \
}
void main() {
  vec2 uv = gl_FragCoord.xy / uResolution;
  ColorStop colors[3];
  colors[0] = ColorStop(uColorStops[0], 0.0);
  colors[1] = ColorStop(uColorStops[1], 0.5);
  colors[2] = ColorStop(uColorStops[2], 1.0);
  vec3 rampColor;
  COLOR_RAMP(colors, uv.x, rampColor);
  float height = snoise(vec2(uv.x * 2.0 + uTime * 0.1, uTime * 0.25)) * 0.5 * uAmplitude;
  height = exp(height);
  height = (uv.y * 2.0 - height + 0.2);
  float intensity = 0.6 * height;
  float midPoint = 0.20;
  float auroraAlpha = smoothstep(midPoint - uBlend * 0.5, midPoint + uBlend * 0.5, intensity);
  vec3 auroraColor = intensity * rampColor;
  fragColor = vec4(auroraColor * auroraAlpha, auroraAlpha);
}`;

export type AuroraProps = {
  colorStops?: [string, string, string];
  amplitude?: number;
  blend?: number;
  speed?: number;
  /** When true the scene stops requesting frames (window hidden, reduced effects). */
  paused?: boolean;
  /** When true the scene glides to its resting look and then stops drawing. */
  still?: boolean;
  className?: string;
};

export default function Aurora({
  colorStops = ["#3A2E8C", "#FFB23F", "#7CF0D6"],
  amplitude = 1,
  blend = 0.5,
  speed = 1,
  paused = false,
  still = false,
  className = "",
}: AuroraProps) {
  const ctn = useRef<HTMLDivElement>(null);
  const live = useRef({ colorStops, amplitude, blend, speed, paused, still });
  const wake = useRef<() => void>(() => {});
  live.current = { colorStops, amplitude, blend, speed, paused, still };

  useEffect(() => {
    const container = ctn.current;
    if (!container) return;
    let renderer: Renderer;
    try {
      renderer = new Renderer({ alpha: true, premultipliedAlpha: true, antialias: false, preserveDrawingBuffer: true, dpr: 0.75 });
    } catch {
      return;
    }
    const gl = renderer.gl;
    gl.clearColor(0, 0, 0, 0);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.canvas.style.backgroundColor = "transparent";

    const geometry = new Triangle(gl);
    if (geometry.attributes.uv) delete (geometry.attributes as Record<string, unknown>).uv;
    const toStops = (stops: string[]) => stops.map((hex) => { const c = new Color(hex); return [c.r, c.g, c.b]; });
    const program = new Program(gl, {
      vertex: VERT,
      fragment: FRAG,
      uniforms: {
        uTime: { value: 0 },
        uAmplitude: { value: amplitude },
        uColorStops: { value: toStops(colorStops) },
        uResolution: { value: [container.offsetWidth, container.offsetHeight] },
        uBlend: { value: blend },
      },
    });
    const mesh = new Mesh(gl, { geometry, program });
    container.appendChild(gl.canvas);

    const resize = () => {
      const width = container.offsetWidth, height = container.offsetHeight;
      renderer.setSize(width, height);
      program.uniforms.uResolution.value = [width, height];
      wake.current(); // resizing clears the canvas
    };
    window.addEventListener("resize", resize);
    resize();

    // Soft, slow light: 24 frames a second look the same as 60 and cost far less.
    const FRAME_MS = 1000 / 24;
    const SETTLE_MS = 1600;
    let raf = 0, last = performance.now(), clock = 0, settle = SETTLE_MS;
    let amp = amplitude;
    const update = (now: number) => {
      raf = 0;
      const p = live.current;
      if (p.paused) return;
      const dt = Math.min(now - last, 100);
      if (dt >= FRAME_MS - 2) {
        last = now;
        clock += dt * 0.001 * p.speed;
        // ease amplitude so playback changes glide instead of snapping
        amp += (p.amplitude - amp) * Math.min(1, dt * 0.0024);
        program.uniforms.uTime.value = clock * 0.6;
        program.uniforms.uAmplitude.value = amp;
        program.uniforms.uBlend.value = p.blend;
        program.uniforms.uColorStops.value = toStops(p.colorStops);
        renderer.render({ scene: mesh });
        settle = p.still ? settle - dt : SETTLE_MS;
        if (settle <= 0) return; // the last frame stays on screen
      }
      raf = requestAnimationFrame(update);
    };
    wake.current = () => {
      settle = SETTLE_MS;
      if (raf) return;
      last = performance.now();
      raf = requestAnimationFrame(update);
    };
    wake.current();

    return () => {
      wake.current = () => {};
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", resize);
      if (gl.canvas.parentNode === container) container.removeChild(gl.canvas);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => wake.current(), [paused, still, amplitude, speed, colorStops[0], colorStops[1], colorStops[2]]); // eslint-disable-line react-hooks/exhaustive-deps

  return <div ref={ctn} className={`rb-aurora ${className}`} aria-hidden="true" />;
}
