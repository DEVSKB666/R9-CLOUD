// Lightweight React Bits components (MIT, reactbits.dev), adapted to TypeScript,
// the SampleVault tokens and the EffectsProvider levels. When effects are "off"
// every component renders its plain, final state so behaviour and tests stay stable.
import {
  Children,
  isValidElement,
  useCallback,
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type HTMLAttributes,
  type ReactNode,
} from "react";
import {
  AnimatePresence,
  animate,
  motion,
  useMotionValue,
  useSpring,
  useTransform,
  type MotionValue,
} from "motion/react";
import { useEffects, useFullEffects } from "../../motion/EffectsProvider";

/* ---------------------------------------------------------------- BlurText */
export function BlurText({
  text,
  as: Tag = "h1",
  className = "",
  delay = 45,
  by = "words",
}: {
  text: string;
  as?: "h1" | "h2" | "h3" | "span" | "p";
  className?: string;
  delay?: number;
  by?: "words" | "letters";
}) {
  const { level } = useEffects();
  if (level === "off") return <Tag className={className}>{text}</Tag>;
  const parts = by === "words" ? text.split(" ") : Array.from(text);
  const blur = level === "full" ? 10 : 0;
  return (
    <Tag className={`rb-blur-text ${className}`} aria-label={text}>
      {parts.map((part, i) => (
        <motion.span
          key={`${text}-${i}`}
          aria-hidden="true"
          style={{ display: "inline-block", willChange: "transform, filter, opacity" }}
          initial={{ opacity: 0, filter: `blur(${blur}px)`, y: level === "full" ? -14 : 0 }}
          animate={{ opacity: 1, filter: "blur(0px)", y: 0 }}
          transition={{ duration: 0.42, delay: (i * delay) / 1000, ease: [0.2, 0.8, 0.2, 1] }}
        >
          {part === " " ? " " : part}
          {by === "words" && i < parts.length - 1 ? " " : null}
        </motion.span>
      ))}
    </Tag>
  );
}

/* --------------------------------------------------------------- ShinyText */
export function ShinyText({
  children,
  className = "",
  speed = 3,
  disabled = false,
}: {
  children: ReactNode;
  className?: string;
  speed?: number;
  disabled?: boolean;
}) {
  const full = useFullEffects();
  return (
    <span
      className={`rb-shiny-text ${full && !disabled ? "is-on" : ""} ${className}`}
      style={{ "--shine-speed": `${speed}s` } as CSSProperties}
    >
      {children}
    </span>
  );
}

/* ------------------------------------------------------------ GradientText */
export function GradientText({
  children,
  className = "",
  speed = 8,
}: {
  children: ReactNode;
  className?: string;
  speed?: number;
}) {
  const full = useFullEffects();
  return (
    <span
      className={`rb-gradient-text ${full ? "is-on" : ""} ${className}`}
      style={{ "--gradient-speed": `${speed}s` } as CSSProperties}
    >
      {children}
    </span>
  );
}

/* ----------------------------------------------------------- SpotlightCard */
export function SpotlightCard({
  children,
  className = "",
  spotlightColor,
  as: Tag = "div",
  ...rest
}: HTMLAttributes<HTMLElement> & {
  spotlightColor?: string;
  as?: "div" | "section" | "article";
}) {
  const ref = useRef<HTMLElement | null>(null);
  const { level } = useEffects();
  const move = (e: React.MouseEvent<HTMLElement>) => {
    rest.onMouseMove?.(e);
    if (level === "off" || !ref.current) return;
    const rect = ref.current.getBoundingClientRect();
    ref.current.style.setProperty("--spot-x", `${e.clientX - rect.left}px`);
    ref.current.style.setProperty("--spot-y", `${e.clientY - rect.top}px`);
  };
  return (
    <Tag
      {...rest}
      ref={ref as never}
      onMouseMove={move}
      className={`rb-spotlight ${className}`}
      style={{ ...(rest.style ?? {}), ...(spotlightColor ? { "--spot-color": spotlightColor } : {}) } as CSSProperties}
    >
      {children}
    </Tag>
  );
}

/* ------------------------------------------------------------- TiltedCard */
export function TiltedCard({
  children,
  className = "",
  rotateAmplitude = 10,
  scaleOnHover = 1.04,
}: {
  children: ReactNode;
  className?: string;
  rotateAmplitude?: number;
  scaleOnHover?: number;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const full = useFullEffects();
  const spring = { damping: 26, stiffness: 120, mass: 1.6 };
  const rotateX = useSpring(0, spring);
  const rotateY = useSpring(0, spring);
  const scale = useSpring(1, spring);
  const glareX = useMotionValue(50);
  const glareY = useMotionValue(50);
  const glare = useTransform(
    [glareX, glareY] as MotionValue<number>[],
    ([x, y]: number[]) => `radial-gradient(circle at ${x}% ${y}%, rgb(255 255 255 / .22), transparent 55%)`,
  );
  if (!full) return <div className={`rb-tilted ${className}`}>{children}</div>;
  return (
    <motion.div
      ref={ref}
      className={`rb-tilted ${className}`}
      style={{ rotateX, rotateY, scale, transformPerspective: 800 }}
      onMouseMove={(e) => {
        const rect = ref.current!.getBoundingClientRect();
        const px = (e.clientX - rect.left) / rect.width;
        const py = (e.clientY - rect.top) / rect.height;
        rotateX.set((0.5 - py) * rotateAmplitude * 2);
        rotateY.set((px - 0.5) * rotateAmplitude * 2);
        glareX.set(px * 100);
        glareY.set(py * 100);
      }}
      onMouseEnter={() => scale.set(scaleOnHover)}
      onMouseLeave={() => {
        rotateX.set(0);
        rotateY.set(0);
        scale.set(1);
      }}
    >
      {children}
      <motion.span className="rb-tilted-glare" style={{ background: glare }} aria-hidden="true" />
    </motion.div>
  );
}

/* ------------------------------------------------------------- GlareHover */
export function GlareHover({
  children,
  className = "",
}: {
  children: ReactNode;
  className?: string;
}) {
  return <div className={`rb-glare ${className}`}>{children}</div>;
}

/* ---------------------------------------------------------------- CountUp */
type CountUpProps = {
  to: number;
  from?: number;
  duration?: number;
  className?: string;
  format?: (n: number) => string;
};
const defaultFormat = (n: number) => Math.round(n).toLocaleString();
export function CountUp(props: CountUpProps) {
  const { level } = useEffects();
  if (level === "off")
    return <span className={`rb-count-up ${props.className ?? ""}`}>{(props.format ?? defaultFormat)(props.to)}</span>;
  return <AnimatedCount {...props} />;
}
function AnimatedCount({ to, from = 0, duration = 1.2, className = "", format = defaultFormat }: CountUpProps) {
  const last = useRef(from);
  const [text, setText] = useState(() => format(from));
  useEffect(() => {
    const controls = animate(last.current, to, {
      duration,
      ease: [0.2, 0.8, 0.2, 1],
      onUpdate: (v) => {
        last.current = v;
        setText(format(v));
      },
      onComplete: () => setText(format(to)),
    });
    // Safety net: always land on the real value even if frames are throttled.
    const settle = setTimeout(() => {
      last.current = to;
      setText(format(to));
    }, duration * 1000 + 400);
    return () => {
      controls.stop();
      clearTimeout(settle);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [to, duration]);
  return <span className={`rb-count-up ${className}`}>{text}</span>;
}

/* ----------------------------------------------------------- AnimatedList */
export function AnimatedList({
  children,
  className = "",
  stagger = 0.04,
  max = 12,
}: {
  children: ReactNode;
  className?: string;
  stagger?: number;
  max?: number;
}) {
  const { level } = useEffects();
  const items = Children.toArray(children);
  if (level === "off") return <div className={className}>{children}</div>;
  return (
    <div className={className}>
      <AnimatePresence initial>
        {items.map((child, i) => (
          <motion.div
            key={isValidElement(child) && child.key != null ? child.key : i}
            className="rb-animated-item"
            layout={level === "full" ? "position" : false}
            initial={{ opacity: 0, scale: 0.96, y: 8 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.96 }}
            transition={{ duration: 0.24, delay: Math.min(i, max) * stagger, ease: [0.2, 0.8, 0.2, 1] }}
          >
            {child}
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

/* ----------------------------------------------------------------- Magnet */
export function Magnet({
  children,
  padding = 40,
  strength = 4,
  className = "",
}: {
  children: ReactNode;
  padding?: number;
  strength?: number;
  className?: string;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const full = useFullEffects();
  const x = useSpring(0, { stiffness: 220, damping: 16 });
  const y = useSpring(0, { stiffness: 220, damping: 16 });
  useEffect(() => {
    if (!full) return;
    const move = (e: MouseEvent) => {
      const el = ref.current;
      if (!el) return;
      const r = el.getBoundingClientRect();
      const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
      const dx = e.clientX - cx, dy = e.clientY - cy;
      if (Math.abs(dx) < r.width / 2 + padding && Math.abs(dy) < r.height / 2 + padding) {
        x.set(dx / strength);
        y.set(dy / strength);
      } else {
        x.set(0);
        y.set(0);
      }
    };
    window.addEventListener("mousemove", move);
    return () => window.removeEventListener("mousemove", move);
  }, [full, padding, strength, x, y]);
  return (
    <motion.span ref={ref} className={`rb-magnet ${className}`} style={full ? { x, y } : undefined}>
      {children}
    </motion.span>
  );
}

/* ------------------------------------------------------------- ClickSpark */
export function ClickSpark({
  children,
  sparkColor = "#FFB23F",
  sparkSize = 9,
  sparkRadius = 18,
  sparkCount = 8,
  duration = 380,
}: {
  children: ReactNode;
  sparkColor?: string;
  sparkSize?: number;
  sparkRadius?: number;
  sparkCount?: number;
  duration?: number;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const sparks = useRef<{ x: number; y: number; angle: number; start: number }[]>([]);
  const raf = useRef(0);
  const full = useFullEffects();

  const draw = useCallback(
    (now: number) => {
      const canvas = canvasRef.current;
      const ctx = canvas?.getContext("2d");
      if (!canvas || !ctx) return;
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      const dpr = window.devicePixelRatio || 1;
      sparks.current = sparks.current.filter((s) => {
        const elapsed = now - s.start;
        if (elapsed >= duration) return false;
        const p = elapsed / duration;
        const eased = p * (2 - p);
        const distance = eased * sparkRadius;
        const lineLength = sparkSize * (1 - eased);
        const x1 = s.x + distance * Math.cos(s.angle), y1 = s.y + distance * Math.sin(s.angle);
        const x2 = s.x + (distance + lineLength) * Math.cos(s.angle);
        const y2 = s.y + (distance + lineLength) * Math.sin(s.angle);
        ctx.strokeStyle = sparkColor;
        ctx.lineWidth = 2 * dpr;
        ctx.lineCap = "round";
        ctx.beginPath();
        ctx.moveTo(x1 * dpr, y1 * dpr);
        ctx.lineTo(x2 * dpr, y2 * dpr);
        ctx.stroke();
        return true;
      });
      raf.current = sparks.current.length ? requestAnimationFrame(draw) : 0;
    },
    [duration, sparkColor, sparkRadius, sparkSize],
  );

  useEffect(() => {
    if (!full) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      canvas.width = window.innerWidth * dpr;
      canvas.height = window.innerHeight * dpr;
    };
    resize();
    const click = (e: PointerEvent) => {
      if (!(e.target as HTMLElement)?.closest?.("button, a, [role=button], [role=tab], [role=menuitem]")) return;
      const now = performance.now();
      for (let i = 0; i < sparkCount; i++)
        sparks.current.push({ x: e.clientX, y: e.clientY, angle: (2 * Math.PI * i) / sparkCount, start: now });
      if (!raf.current) raf.current = requestAnimationFrame(draw);
    };
    window.addEventListener("resize", resize);
    window.addEventListener("pointerdown", click);
    return () => {
      window.removeEventListener("resize", resize);
      window.removeEventListener("pointerdown", click);
      cancelAnimationFrame(raf.current);
      raf.current = 0;
    };
  }, [full, draw, sparkCount]);

  return (
    <>
      {children}
      {full && <canvas ref={canvasRef} className="rb-click-spark" aria-hidden="true" />}
    </>
  );
}

/* ------------------------------------------------------------- StarBorder */
export function StarBorder({
  children,
  className = "",
  speed = "5s",
}: {
  children: ReactNode;
  className?: string;
  speed?: string;
}) {
  const full = useFullEffects();
  return (
    <span className={`rb-star-border ${full ? "is-on" : ""} ${className}`} style={{ "--star-speed": speed } as CSSProperties}>
      <span className="rb-star rb-star-bottom" aria-hidden="true" />
      <span className="rb-star rb-star-top" aria-hidden="true" />
      {children}
    </span>
  );
}

/* ---------------------------------------------------------------- Squares */
export function Squares({
  speed = 0.25,
  squareSize = 36,
  direction = "diagonal",
  className = "",
}: {
  speed?: number;
  squareSize?: number;
  direction?: "diagonal" | "up" | "right";
  className?: string;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const { level, visible } = useEffects();
  useEffect(() => {
    const canvas = canvasRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx || level === "off") return;
    let raf = 0, ox = 0, oy = 0;
    let hover: { x: number; y: number } | null = null;
    const style = getComputedStyle(canvas);
    const line = style.getPropertyValue("--line").trim() || "#2E2A4D";
    const glow = style.getPropertyValue("--signal").trim() || "#FFB23F";
    const resize = () => {
      canvas.width = canvas.offsetWidth;
      canvas.height = canvas.offsetHeight;
    };
    const draw = () => {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      const sx = Math.floor(ox / squareSize) * squareSize;
      const sy = Math.floor(oy / squareSize) * squareSize;
      ctx.lineWidth = 1;
      for (let x = sx; x < canvas.width + squareSize; x += squareSize)
        for (let y = sy; y < canvas.height + squareSize; y += squareSize) {
          const px = x - (ox % squareSize), py = y - (oy % squareSize);
          const isHover = hover && hover.x >= px && hover.x < px + squareSize && hover.y >= py && hover.y < py + squareSize;
          if (isHover) {
            ctx.fillStyle = glow + "22";
            ctx.fillRect(px, py, squareSize, squareSize);
          }
          ctx.strokeStyle = line;
          ctx.strokeRect(px + 0.5, py + 0.5, squareSize, squareSize);
        }
      const fade = ctx.createRadialGradient(canvas.width / 2, canvas.height / 2, 0, canvas.width / 2, canvas.height / 2, Math.hypot(canvas.width, canvas.height) / 2);
      fade.addColorStop(0, "rgba(0,0,0,0)");
      fade.addColorStop(1, "rgba(0,0,0,1)");
      ctx.globalCompositeOperation = "destination-out";
      ctx.fillStyle = fade;
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      ctx.globalCompositeOperation = "source-over";
    };
    const tick = () => {
      if (level === "full" && visible) {
        const s = Math.max(speed, 0.1);
        if (direction !== "up") ox = (ox - s + squareSize) % squareSize;
        if (direction !== "right") oy = (oy - s + squareSize) % squareSize;
      }
      draw();
      raf = requestAnimationFrame(tick);
    };
    const move = (e: MouseEvent) => {
      const r = canvas.getBoundingClientRect();
      hover = { x: e.clientX - r.left, y: e.clientY - r.top };
    };
    const leave = () => (hover = null);
    resize();
    window.addEventListener("resize", resize);
    canvas.addEventListener("mousemove", move);
    canvas.addEventListener("mouseleave", leave);
    if (level === "full") raf = requestAnimationFrame(tick);
    else draw();
    return () => {
      cancelAnimationFrame(raf);
      window.removeEventListener("resize", resize);
      canvas.removeEventListener("mousemove", move);
      canvas.removeEventListener("mouseleave", leave);
    };
  }, [level, visible, speed, squareSize, direction]);
  return <canvas ref={canvasRef} className={`rb-squares ${className}`} aria-hidden="true" />;
}

/* ------------------------------------------------------------------- Dock */
export type DockItem = { icon: ReactNode; label: string; onClick: () => void; active?: boolean };
export function Dock({ items, className = "" }: { items: DockItem[]; className?: string }) {
  const mouseX = useMotionValue(Infinity);
  const full = useFullEffects();
  return (
    <motion.nav
      className={`rb-dock ${className}`}
      aria-label="Dock"
      onMouseMove={(e) => full && mouseX.set(e.pageX)}
      onMouseLeave={() => mouseX.set(Infinity)}
    >
      {items.map((item) => (
        <DockButton key={item.label} item={item} mouseX={mouseX} magnify={full} />
      ))}
    </motion.nav>
  );
}
function DockButton({ item, mouseX, magnify }: { item: DockItem; mouseX: MotionValue<number>; magnify: boolean }) {
  const ref = useRef<HTMLButtonElement>(null);
  const distance = useTransform(mouseX, (v) => {
    const r = ref.current?.getBoundingClientRect() ?? { x: 0, width: 44 };
    return v - r.x - r.width / 2;
  });
  const size = useSpring(useTransform(distance, [-120, 0, 120], [44, 60, 44]), { mass: 0.1, stiffness: 160, damping: 13 });
  return (
    <motion.button
      ref={ref}
      type="button"
      className={`rb-dock-item ${item.active ? "is-active" : ""}`}
      style={magnify ? { width: size, height: size } : undefined}
      onClick={item.onClick}
      aria-label={item.label}
      aria-current={item.active ? "page" : undefined}
      title={item.label}
    >
      {item.icon}
      {item.active && <motion.span layoutId="dock-led" className="rb-dock-led" />}
    </motion.button>
  );
}
