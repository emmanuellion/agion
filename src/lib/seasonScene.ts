/**
 * The seasonal scene over an empty conversation: particles in a small 3D
 * space, projected on a canvas. Depth gives size, speed and blur; the pointer
 * moves the camera and pushes what it touches; a click sends a gust.
 */

export type SeasonKind = "winter" | "spring" | "summer" | "autumn";

interface Particle {
  /** World position in pixels on the plane of the camera; z goes from 0 (near) to 1 (far). */
  x: number;
  y: number;
  z: number;
  vx: number;
  vy: number;
  size: number;
  /** Rotation around the three axes, and the speed of each. */
  rx: number;
  ry: number;
  rz: number;
  sy: number;
  sz: number;
  phase: number;
  /** Picks a colour of the season. */
  hue: number;
  alpha: number;
}

interface Look {
  a: string;
  b: string;
  c: string;
  glow: string;
}

const COUNT: Record<SeasonKind, number> = { winter: 92, spring: 68, summer: 42, autumn: 68 };
/** How strongly depth shrinks what is far. */
const DEPTH = 2.4;
const TAU = Math.PI * 2;

export function startSeason(canvas: HTMLCanvasElement, kind: SeasonKind): () => void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return () => {};
  const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
  let w = 1;
  let h = 1;
  let particles: Particle[] = [];
  let raf = 0;
  let alive = true;
  let last = performance.now();
  let time = 0;
  const cam = { x: 0, y: 0, tx: 0, ty: 0 };
  const pointer = { x: -9999, y: -9999 };
  let look = readLook(canvas);

  const resize = () => {
    const rect = canvas.getBoundingClientRect();
    w = Math.max(1, rect.width);
    h = Math.max(1, rect.height);
    const dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    if (particles.length === 0) particles = spawn(kind, w, h);
  };

  // The scene sits behind the page: the pointer is heard on the conversation.
  const host: HTMLElement = (canvas.closest(".main") as HTMLElement | null) ?? canvas;
  const onMove = (event: PointerEvent) => {
    const rect = canvas.getBoundingClientRect();
    const x = event.clientX - rect.left;
    const y = event.clientY - rect.top;
    pointer.x = x;
    pointer.y = y;
    cam.tx = (x / w - 0.5) * 2;
    cam.ty = (y / h - 0.5) * 2;
  };
  const onLeave = () => {
    pointer.x = -9999;
    pointer.y = -9999;
    cam.tx = 0;
    cam.ty = 0;
  };
  const onDown = (event: PointerEvent) => {
    const rect = canvas.getBoundingClientRect();
    gust(particles, event.clientX - rect.left, event.clientY - rect.top, w, h, cam);
  };

  const frame = (now: number) => {
    if (!alive) return;
    raf = requestAnimationFrame(frame);
    if (document.hidden) {
      last = now;
      return;
    }
    const dt = Math.min(0.05, (now - last) / 1000);
    last = now;
    time += dt;
    step(particles, kind, dt, time, w, h, cam, pointer);
    draw(ctx, particles, kind, time, w, h, cam, look);
  };

  resize();
  const observer = new ResizeObserver(resize);
  observer.observe(canvas);
  const theme = new MutationObserver(() => {
    look = readLook(canvas);
  });
  theme.observe(document.documentElement, { attributeFilter: ["data-theme", "data-palette"] });

  if (reduced) {
    // One still picture: the scene without its motion.
    draw(ctx, particles, kind, 0, w, h, cam, look);
    return () => {
      observer.disconnect();
      theme.disconnect();
    };
  }

  // The first picture right away, so the scene is there before the first frame.
  draw(ctx, particles, kind, 0, w, h, cam, look);
  host.addEventListener("pointermove", onMove);
  host.addEventListener("pointerleave", onLeave);
  host.addEventListener("pointerdown", onDown);
  raf = requestAnimationFrame(frame);
  return () => {
    alive = false;
    cancelAnimationFrame(raf);
    observer.disconnect();
    theme.disconnect();
    host.removeEventListener("pointermove", onMove);
    host.removeEventListener("pointerleave", onLeave);
    host.removeEventListener("pointerdown", onDown);
  };
}

function readLook(el: HTMLElement): Look {
  const style = getComputedStyle(el);
  const get = (name: string, fallback: string) => style.getPropertyValue(name).trim() || fallback;
  return {
    a: get("--season-a", "#ffffff"),
    b: get("--season-b", "#cfe6ff"),
    c: get("--season-c", "#93c5fd"),
    glow: get("--season-glow", "#bfdbfe"),
  };
}

function spawn(kind: SeasonKind, w: number, h: number): Particle[] {
  return Array.from({ length: COUNT[kind] }, () => make(kind, w, h, true));
}

function make(kind: SeasonKind, w: number, h: number, anywhere: boolean): Particle {
  const p: Particle = {
    x: (Math.random() - 0.5) * w * 1.5,
    y: anywhere ? (Math.random() - 0.5) * h * 1.4 : -h * 0.8,
    z: Math.random(),
    vx: 0,
    vy: 0,
    size: 4,
    rx: 0,
    ry: Math.random() * TAU,
    rz: Math.random() * TAU,
    sy: 0,
    sz: 0,
    phase: Math.random() * TAU,
    hue: Math.random(),
    alpha: 0.55 + Math.random() * 0.45,
  };
  switch (kind) {
    case "winter":
      p.size = 4 + Math.random() * 6;
      p.vy = 14 + Math.random() * 34;
      p.vx = (Math.random() - 0.5) * 10;
      p.sy = (Math.random() - 0.5) * 1.6;
      p.sz = (Math.random() - 0.5) * 0.8;
      break;
    case "spring":
      p.size = 7 + Math.random() * 8;
      p.vy = 10 + Math.random() * 26;
      p.vx = (Math.random() - 0.5) * 16;
      p.sy = (Math.random() - 0.5) * 2.4;
      p.sz = (Math.random() - 0.5) * 1.6;
      break;
    case "summer":
      p.size = 2 + Math.random() * 2.6;
      p.vx = (Math.random() - 0.5) * 22;
      p.vy = (Math.random() - 0.5) * 16;
      break;
    case "autumn":
      p.size = 7 + Math.random() * 9;
      p.vy = 16 + Math.random() * 36;
      p.vx = (Math.random() - 0.5) * 14;
      p.sy = (Math.random() - 0.5) * 2.2;
      p.sz = (Math.random() - 0.5) * 1.8;
      break;
  }
  return p;
}

/** The wind of the season, in pixels per second, at a moment. */
function windAt(kind: SeasonKind, time: number): number {
  const strength = kind === "autumn" ? 46 : kind === "spring" ? 34 : kind === "winter" ? 22 : 0;
  return (Math.sin(time * 0.33) * 0.6 + Math.sin(time * 0.13 + 1.7) * 0.4) * strength;
}

/** Where a particle lands on the canvas, and how much depth shrinks it. */
export function project(
  p: { x: number; y: number; z: number },
  cam: { x: number; y: number },
  w: number,
  h: number,
): { x: number; y: number; s: number } {
  const s = 1 / (1 + p.z * DEPTH);
  return {
    x: w / 2 + p.x * s - cam.x * (1 - p.z) * 46,
    y: h / 2 + p.y * s - cam.y * (1 - p.z) * 46,
    s,
  };
}

function step(
  particles: Particle[],
  kind: SeasonKind,
  dt: number,
  time: number,
  w: number,
  h: number,
  cam: { x: number; y: number; tx: number; ty: number },
  pointer: { x: number; y: number },
) {
  const ease = Math.min(1, dt * 4);
  cam.x += (cam.tx - cam.x) * ease;
  cam.y += (cam.ty - cam.y) * ease;
  const wind = windAt(kind, time);
  const reach = 120;
  for (let i = 0; i < particles.length; i++) {
    const p = particles[i];
    if (kind === "summer") {
      // Fireflies wander on their own, drawn to nothing.
      p.vx += Math.sin(time * 0.9 + p.phase) * 16 * dt;
      p.vy += Math.cos(time * 0.7 + p.phase * 1.3) * 13 * dt;
      p.vx *= 1 - 0.5 * dt;
      p.vy *= 1 - 0.5 * dt;
      p.x += p.vx * dt;
      p.y += p.vy * dt;
      if (p.x < -w * 0.75) p.x = w * 0.75;
      else if (p.x > w * 0.75) p.x = -w * 0.75;
      if (p.y < -h * 0.75) p.y = h * 0.75;
      else if (p.y > h * 0.75) p.y = -h * 0.75;
    } else {
      const sway = Math.sin(time * 0.8 + p.phase) * (kind === "winter" ? 10 : 18);
      p.x += (p.vx + wind * (0.5 + p.z) + sway) * dt;
      p.y += p.vy * (0.6 + p.z * 0.8) * dt;
      p.ry += p.sy * dt;
      p.rz += p.sz * dt;
      const s = 1 / (1 + p.z * DEPTH);
      if (p.y * s > h * 0.62) {
        Object.assign(p, make(kind, w, h, false));
        continue;
      }
      if (p.x > w * 0.85) p.x = -w * 0.85;
      else if (p.x < -w * 0.85) p.x = w * 0.85;
    }
    // What the pointer touches is pushed away, then drifts back to its course.
    if (pointer.x > -9000) {
      const at = project(p, cam, w, h);
      const dx = at.x - pointer.x;
      const dy = at.y - pointer.y;
      const d = Math.hypot(dx, dy);
      if (d > 0.01 && d < reach) {
        const push = (1 - d / reach) * 420 * dt;
        p.vx += (dx / d) * push;
        p.vy += (dy / d) * push;
      }
    }
    // Friction brings the pushed particles back to their own speed.
    p.vx *= 1 - 0.9 * dt;
    p.vy *= 1 - 0.9 * dt;
  }
}

/** A click sends a gust from where it landed. */
function gust(
  particles: Particle[],
  x: number,
  y: number,
  w: number,
  h: number,
  cam: { x: number; y: number },
) {
  const reach = 260;
  for (const p of particles) {
    const at = project(p, cam, w, h);
    const dx = at.x - x;
    const dy = at.y - y;
    const d = Math.hypot(dx, dy);
    if (d > 0.01 && d < reach) {
      const kick = (1 - d / reach) * 520;
      p.vx += (dx / d) * kick;
      p.vy += (dy / d) * kick;
    }
  }
}

function draw(
  ctx: CanvasRenderingContext2D,
  particles: Particle[],
  kind: SeasonKind,
  time: number,
  w: number,
  h: number,
  cam: { x: number; y: number },
  look: Look,
) {
  ctx.clearRect(0, 0, w, h);
  // Far first, so what is near covers what is behind it.
  const order = [...particles].sort((a, b) => b.z - a.z);
  for (const p of order) {
    const at = project(p, cam, w, h);
    if (at.x < -90 || at.x > w + 90 || at.y < -90 || at.y > h + 90) continue;
    const r = p.size * at.s;
    const alpha = p.alpha * (0.45 + 0.55 * (1 - p.z));
    switch (kind) {
      case "winter":
        snowflake(ctx, at.x, at.y, r, p, alpha, time, look);
        break;
      case "spring":
        petal(ctx, at.x, at.y, r, p, alpha, look);
        break;
      case "summer":
        firefly(ctx, at.x, at.y, r, p, alpha, time, look);
        break;
      case "autumn":
        leaf(ctx, at.x, at.y, r, p, alpha, look);
        break;
    }
  }
}

function snowflake(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  r: number,
  p: Particle,
  alpha: number,
  time: number,
  look: Look,
) {
  const twinkle = 0.7 + 0.3 * Math.sin(time * 2.2 + p.phase);
  const a = alpha * twinkle;
  if (p.z > 0.55) {
    // Far flakes melt into soft discs of light.
    const g = ctx.createRadialGradient(x, y, 0, x, y, r * 1.8);
    g.addColorStop(0, rgba(look.a, a * 0.85));
    g.addColorStop(1, rgba(look.a, 0));
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(x, y, r * 1.8, 0, TAU);
    ctx.fill();
    return;
  }
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(p.rz);
  // Turning around its vertical axis: the crystal narrows and widens.
  ctx.scale(Math.max(0.16, Math.abs(Math.cos(p.ry))), 1);
  ctx.strokeStyle = rgba(look.a, a);
  ctx.lineWidth = Math.max(0.6, r * 0.2);
  ctx.lineCap = "round";
  ctx.shadowColor = look.glow;
  ctx.shadowBlur = r * 1.4;
  for (let k = 0; k < 6; k++) {
    ctx.rotate(Math.PI / 3);
    ctx.beginPath();
    ctx.moveTo(0, 0);
    ctx.lineTo(0, -r * 1.9);
    ctx.moveTo(0, -r * 1.05);
    ctx.lineTo(r * 0.5, -r * 1.45);
    ctx.moveTo(0, -r * 1.05);
    ctx.lineTo(-r * 0.5, -r * 1.45);
    ctx.stroke();
  }
  ctx.restore();
}

function petal(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  r: number,
  p: Particle,
  alpha: number,
  look: Look,
) {
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(p.rz);
  ctx.scale(Math.max(0.12, Math.abs(Math.cos(p.ry))), 1);
  ctx.fillStyle = rgba(p.hue < 0.5 ? look.a : look.b, alpha);
  ctx.beginPath();
  ctx.moveTo(0, -r);
  ctx.bezierCurveTo(r * 0.95, -r * 0.45, r * 0.75, r * 0.65, 0, r);
  ctx.bezierCurveTo(-r * 0.75, r * 0.65, -r * 0.95, -r * 0.45, 0, -r);
  ctx.fill();
  ctx.strokeStyle = rgba(look.c, alpha * 0.45);
  ctx.lineWidth = Math.max(0.5, r * 0.07);
  ctx.beginPath();
  ctx.moveTo(0, -r * 0.75);
  ctx.lineTo(0, r * 0.75);
  ctx.stroke();
  ctx.restore();
}

function leaf(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  r: number,
  p: Particle,
  alpha: number,
  look: Look,
) {
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(p.rz);
  ctx.scale(Math.max(0.1, Math.abs(Math.cos(p.ry))), 1);
  ctx.fillStyle = rgba(p.hue < 0.34 ? look.a : p.hue < 0.67 ? look.b : look.c, alpha);
  ctx.beginPath();
  ctx.moveTo(0, -r);
  ctx.quadraticCurveTo(r * 0.95, -r * 0.15, 0, r);
  ctx.quadraticCurveTo(-r * 0.95, -r * 0.15, 0, -r);
  ctx.fill();
  ctx.strokeStyle = rgba(look.glow, alpha * 0.4);
  ctx.lineWidth = Math.max(0.5, r * 0.06);
  ctx.beginPath();
  ctx.moveTo(0, -r * 0.85);
  ctx.lineTo(0, r * 0.85);
  ctx.stroke();
  ctx.restore();
}

function firefly(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  r: number,
  p: Particle,
  alpha: number,
  time: number,
  look: Look,
) {
  const pulse = 0.3 + 0.7 * (0.5 + 0.5 * Math.sin(time * 1.7 + p.phase));
  const a = alpha * pulse;
  const g = ctx.createRadialGradient(x, y, 0, x, y, r * 6);
  g.addColorStop(0, rgba(look.a, a));
  g.addColorStop(0.35, rgba(look.glow, a * 0.5));
  g.addColorStop(1, rgba(look.glow, 0));
  ctx.fillStyle = g;
  ctx.beginPath();
  ctx.arc(x, y, r * 6, 0, TAU);
  ctx.fill();
  ctx.fillStyle = rgba(look.b, Math.min(1, a * 1.2));
  ctx.beginPath();
  ctx.arc(x, y, r * 0.9, 0, TAU);
  ctx.fill();
}

/** A CSS colour with an alpha, whatever its notation. */
export function rgba(color: string, alpha: number): string {
  const a = Math.max(0, Math.min(1, alpha));
  const hex = color.trim().match(/^#([0-9a-f]{3}|[0-9a-f]{6})$/i);
  if (hex) {
    const raw = hex[1];
    const full = raw.length === 3 ? raw.replace(/./g, (c) => c + c) : raw;
    const n = parseInt(full, 16);
    return `rgba(${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}, ${a})`;
  }
  const rgb = color.match(/^rgba?\(([^)]+)\)$/i);
  if (rgb) {
    const parts = rgb[1].split(/[\s,/]+/).filter(Boolean);
    if (parts.length >= 3) return `rgba(${parts[0]}, ${parts[1]}, ${parts[2]}, ${a})`;
  }
  return color;
}
