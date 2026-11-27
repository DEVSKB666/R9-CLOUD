/**
 * R9CLOUD intro: the logo bursts in from a warp field, then the R9CLUB members
 * glide through a 3D coverflow, then everything flies into a row and the screen
 * zooms through into the app. Skippable (click, Esc, Enter, Space, Skip button).
 * With effects off or reduced motion it is a short, calm crossfade.
 */
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronRight, Volume2, VolumeX } from "lucide-react";
import { t } from "../../i18n";
import { useEffects } from "../../motion/EffectsProvider";
import { brand, members } from "./members";
import { RetroBeach } from "./RetroBeach";
import { createIntroAudio, introSoundEnabled, setIntroSoundEnabled, type IntroAudio } from "./introAudio";
import "../../styles/intro.css";

/** Scene timings in ms (exported for tests). */
export const INTRO = {
  logo: 2800,
  member: 1500,
  finale: 1500,
  exit: 600,
  calmLogo: 900,
  calmMembers: 1300,
};

export function introLength(calm: boolean) {
  return calm ? INTRO.calmLogo + INTRO.calmMembers : INTRO.logo + INTRO.member * members.length + INTRO.finale + INTRO.exit;
}

function useCalm() {
  const { level } = useEffects();
  const reduced = typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  return level === "off" || reduced;
}

/** Warp-speed light streaks from the centre, tinted with the current accent. */
function WarpField({ color, speed }: { color: string; speed: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const tint = useRef(color);
  const velocity = useRef(speed);
  tint.current = color;
  velocity.current = speed;
  useEffect(() => {
    const el = canvas.current;
    const ctx = el?.getContext("2d");
    if (!el || !ctx) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const resize = () => {
      el.width = el.clientWidth * dpr;
      el.height = el.clientHeight * dpr;
    };
    resize();
    window.addEventListener("resize", resize);
    const stars = Array.from({ length: 260 }, () => ({ x: Math.random() * 2 - 1, y: Math.random() * 2 - 1, z: Math.random() }));
    let frame = 0;
    let last = performance.now();
    const draw = (now: number) => {
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      const { width: w, height: h } = el;
      // Transparent streaks over the beach (no trails painted on the scene).
      ctx.clearRect(0, 0, w, h);
      ctx.globalCompositeOperation = "lighter";
      ctx.lineCap = "round";
      for (const s of stars) {
        const pz = s.z;
        s.z -= dt * velocity.current;
        if (s.z <= 0.02) {
          s.x = Math.random() * 2 - 1;
          s.y = Math.random() * 2 - 1;
          s.z = 1;
          continue;
        }
        const scale = Math.max(w, h) * 0.5;
        const x1 = w / 2 + (s.x / pz) * scale * 0.35;
        const y1 = h / 2 + (s.y / pz) * scale * 0.35;
        const x2 = w / 2 + (s.x / s.z) * scale * 0.35;
        const y2 = h / 2 + (s.y / s.z) * scale * 0.35;
        const alpha = Math.min(1, (1 - s.z) * 1.4);
        ctx.strokeStyle = Math.random() < 0.82 ? `rgba(255,255,255,${alpha * 0.7})` : tint.current;
        ctx.globalAlpha = alpha;
        ctx.lineWidth = (1 - s.z) * 2.6 * dpr;
        ctx.beginPath();
        ctx.moveTo(x1, y1);
        ctx.lineTo(x2, y2);
        ctx.stroke();
      }
      ctx.globalAlpha = 1;
      frame = requestAnimationFrame(draw);
    };
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", resize);
    };
  }, []);
  return <canvas ref={canvas} className="intro-warp" aria-hidden="true" />;
}

const GLYPHS = "!<>-_\\/[]{}=+*^?#ABCDEFGHJKLMNPRSTUVXYZ0123456789";

/** Letters resolve one by one out of scrambled glyphs. */
function ScrambleText({ text, duration = 650 }: { text: string; duration?: number }) {
  const [shown, setShown] = useState(text.replace(/\S/g, " "));
  useEffect(() => {
    const start = performance.now();
    let frame = 0;
    const tick = (now: number) => {
      const p = Math.min(1, (now - start) / duration);
      const settled = Math.floor(p * text.length);
      setShown(
        text
          .split("")
          .map((c, i) => (c === " " || i < settled ? c : GLYPHS[Math.floor(Math.random() * GLYPHS.length)]))
          .join(""),
      );
      if (p < 1) frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [text, duration]);
  return <span aria-label={text}>{shown}</span>;
}

type Scene = { kind: "logo" } | { kind: "member"; index: number } | { kind: "finale" } | { kind: "exit" };

export function Intro({ onDone }: { onDone: () => void }) {
  // Decided once: a later change (preferences loading, a parent re-render) must
  // never restart or switch the running timeline.
  const calmNow = useCalm();
  const [calm] = useState(calmNow);
  const [scene, setScene] = useState<Scene>({ kind: "logo" });
  // Narrow screens: a tighter, smaller finale row so all four cards fit.
  const [narrow] = useState(() => typeof window !== "undefined" && window.innerWidth < 620);
  const rowStep = narrow ? 34 : 50;
  const rowScale = narrow ? 0.3 : 0.42;
  const done = useRef(false);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  const finish = useCallback(() => {
    if (done.current) return;
    done.current = true;
    onDoneRef.current();
  }, []);

  // Soundtrack (synthesized). Autoplay may be blocked until a gesture: then a
  // "sound on" button resumes it without skipping the intro.
  const audio = useRef<IntroAudio | null>(null);
  const [soundOn, setSoundOn] = useState(introSoundEnabled);
  const [audioBlocked, setAudioBlocked] = useState(false);
  useEffect(() => {
    const a = createIntroAudio({ calm, muted: !introSoundEnabled() });
    audio.current = a;
    if (a) {
      void a.resume().then((ok) => {
        setAudioBlocked(!ok);
        if (ok && !calm) a.logo();
      });
    }
    return () => {
      a?.stop(0.4);
      audio.current = null;
    };
  }, [calm]);
  useEffect(() => {
    if (scene.kind === "member") audio.current?.member(scene.index);
    if (scene.kind === "finale" && !calm) audio.current?.finale();
  }, [scene, calm]);
  const toggleSound = (e: React.MouseEvent) => {
    e.stopPropagation();
    const a = audio.current;
    if (audioBlocked && a) {
      void a.resume().then((ok) => setAudioBlocked(!ok));
      a.setMuted(false);
      setSoundOn(true);
      setIntroSoundEnabled(true);
      return;
    }
    const next = !soundOn;
    setSoundOn(next);
    setIntroSoundEnabled(next);
    a?.setMuted(!next);
  };

  // Preload the member art while the logo plays.
  useEffect(() => {
    (window as unknown as { __introMountedAt?: number }).__introMountedAt = performance.now();
    for (const m of members) new Image().src = m.image;
  }, []);

  // Timeline.
  useEffect(() => {
    const timers: number[] = [];
    const at = (ms: number, fn: () => void) => timers.push(window.setTimeout(fn, ms));
    if (calm) {
      at(INTRO.calmLogo, () => setScene({ kind: "finale" }));
      at(INTRO.calmLogo + INTRO.calmMembers, finish);
    } else {
      let ms = INTRO.logo;
      members.forEach((_, index) => {
        at(ms, () => setScene({ kind: "member", index }));
        ms += INTRO.member;
      });
      at(ms, () => setScene({ kind: "finale" }));
      ms += INTRO.finale;
      at(ms, () => setScene({ kind: "exit" }));
      at(ms + INTRO.exit, finish);
    }
    return () => timers.forEach(clearTimeout);
  }, [calm, finish]);

  // Skip from the keyboard.
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (["Escape", "Enter", " "].includes(e.key)) {
        e.preventDefault();
        finish();
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [finish]);

  const current = scene.kind === "member" ? members[scene.index] : null;
  const accent = current?.accent ?? "#FFB23F";
  const progress = scene.kind === "logo" ? 0 : scene.kind === "member" ? scene.index + 1 : members.length + 1;
  const dots = useMemo(() => Array.from({ length: members.length + 2 }, (_, i) => i), []);

  return (
    <motion.div
      className={`intro ${calm ? "is-calm" : ""}`}
      role="dialog"
      aria-modal="true"
      aria-label={t("R9CLUB intro")}
      style={{ "--accent": accent } as React.CSSProperties}
      onClick={finish}
      animate={scene.kind === "exit" ? { scale: 1.35, opacity: 0 } : { scale: 1, opacity: 1 }}
      transition={{ duration: INTRO.exit / 1000, ease: [0.7, 0, 0.84, 0] }}
    >
      <RetroBeach tint={current?.accent} still={calm} />
      {!calm && (scene.kind === "logo" || scene.kind === "finale") && <WarpField color={accent} speed={scene.kind === "logo" ? 0.9 : 1.6} />}

      {/* Member backdrop: blurred, colour-washed art with a slow drift. */}
      <AnimatePresence>
        {current && !calm && (
          <motion.div
            key={current.id}
            className="intro-backdrop"
            style={{ backgroundImage: `url(${current.backdrop})` }}
            initial={{ opacity: 0, scale: 1.25 }}
            animate={{ opacity: 0.28, scale: 1.12 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 1.2, ease: "easeOut" }}
          />
        )}
      </AnimatePresence>

      {/* Scene 1: logo. */}
      <AnimatePresence>
        {scene.kind === "logo" && (
          <motion.div
            className="intro-logo-scene"
            exit={{ opacity: 0, scale: 0.86 }}
            transition={{ duration: 0.45 }}
          >
            {!calm && <span className="intro-shockwave" aria-hidden="true" />}
            {!calm && <span className="intro-shockwave is-late" aria-hidden="true" />}
            <div className="intro-logo-wrap">
              {!calm && <img className="intro-logo-ghost is-red" src={brand.logo} alt="" aria-hidden="true" />}
              {!calm && <img className="intro-logo-ghost is-cyan" src={brand.logo} alt="" aria-hidden="true" />}
              {!calm && <img className="intro-logo-glow" src={brand.logo} alt="" aria-hidden="true" />}
              <img className="intro-logo" src={brand.logo} alt="R9-CLOUD" draggable={false} />
              {!calm && <span className="intro-logo-sweep" aria-hidden="true" style={{ maskImage: `url(${brand.logo})`, WebkitMaskImage: `url(${brand.logo})` }} />}
            </div>
            <motion.p
              className="intro-presents"
              initial={{ opacity: 0, letterSpacing: "1.2em" }}
              animate={{ opacity: 1, letterSpacing: "0.5em" }}
              transition={{ delay: calm ? 0.2 : 1.2, duration: 1.1, ease: "easeOut" }}
            >
              {t("R9CLUB presents")}
            </motion.p>
          </motion.div>
        )}
      </AnimatePresence>

      {/* Scene 2: member coverflow, then the finale row. */}
      {(scene.kind === "member" || scene.kind === "finale" || scene.kind === "exit") && (
        <div className="intro-stage">
          {members.map((m, i) => {
            const finale = scene.kind !== "member";
            const offset = scene.kind === "member" ? i - scene.index : 0;
            const target = finale
              ? { x: `${(i - (members.length - 1) / 2) * rowStep}%`, y: "8%", rotateY: 0, scale: rowScale, opacity: 1 }
              : {
                  x: `${offset * 58}%`,
                  y: "0%",
                  rotateY: offset === 0 ? 0 : offset < 0 ? 38 : -38,
                  scale: offset === 0 ? 1 : 0.7,
                  opacity: Math.abs(offset) > 2 ? 0 : offset === 0 ? 1 : 0.45,
                };
            return (
              <motion.figure
                key={m.id}
                className={`intro-card ${offset === 0 && !finale ? "is-current" : ""}`}
                style={{ zIndex: 10 - Math.abs(offset), "--card-accent": m.accent, "--card-glow": m.glow } as React.CSSProperties}
                initial={calm ? { opacity: 0, x: `${(i - (members.length - 1) / 2) * rowStep}%`, y: "8%", scale: rowScale } : { x: `${(i + 1) * 70}%`, rotateY: -60, scale: 0.6, opacity: 0 }}
                animate={target}
                transition={calm ? { duration: 0.6, delay: i * 0.08 } : { type: "spring", stiffness: 90, damping: 18, mass: 0.9, delay: finale ? i * 0.06 : 0 }}
              >
                <img src={m.image} alt={m.name} draggable={false} />
                <motion.span
                  className="intro-card-shade"
                  aria-hidden="true"
                  animate={{ opacity: finale || offset === 0 ? 0 : 0.5 }}
                  transition={{ duration: 0.5 }}
                />
                {finale && <figcaption>{m.name}</figcaption>}
              </motion.figure>
            );
          })}
          {/* Name of the current member. */}
          <AnimatePresence mode="wait">
            {current && (
              <motion.div
                key={current.id}
                className="intro-name"
                initial={{ opacity: 0, y: 24 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -16 }}
                transition={{ duration: 0.35 }}
              >
                <small>R9CLUB</small>
                <strong>
                  <ScrambleText text={current.name} />
                </strong>
                <motion.i initial={{ scaleX: 0 }} animate={{ scaleX: 1 }} transition={{ delay: 0.25, duration: 0.6, ease: "easeOut" }} />
              </motion.div>
            )}
          </AnimatePresence>
          {/* Light-streak wipe on every change. */}
          {current && !calm && <span key={`wipe-${current.id}`} className="intro-wipe" aria-hidden="true" />}
          {scene.kind !== "member" && (
            <motion.img
              className="intro-logo-small"
              src={brand.logo}
              alt=""
              aria-hidden="true"
              initial={{ opacity: 0, y: -30, scale: 0.9 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              transition={{ duration: 0.6, ease: "easeOut" }}
            />
          )}
          {scene.kind === "finale" && !calm && <span className="intro-flash" aria-hidden="true" />}
        </div>
      )}

      <div className="intro-dots" aria-hidden="true">
        {dots.map((i) => (
          <i key={i} className={i <= progress ? "is-on" : ""} />
        ))}
      </div>
      <button
        type="button"
        className={`intro-sound ${audioBlocked ? "is-blocked" : ""}`}
        aria-pressed={soundOn && !audioBlocked}
        aria-label={t(audioBlocked ? "Turn sound on" : soundOn ? "Mute" : "Turn sound on")}
        onClick={toggleSound}
      >
        {soundOn && !audioBlocked ? <Volume2 size={16} /> : <VolumeX size={16} />}
        {audioBlocked && <span>{t("Tap for sound")}</span>}
      </button>
      <button
        type="button"
        className="intro-skip"
        onClick={(e) => {
          e.stopPropagation();
          finish();
        }}
      >
        {t("Skip")} <ChevronRight size={14} />
      </button>
    </motion.div>
  );
}
