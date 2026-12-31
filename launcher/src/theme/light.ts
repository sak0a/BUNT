// The light on the edges of the glass. It follows the pointer a little behind, and every pane shows it where its edge is
// nearest, with a weaker reflection on the other side. styles/glass.css draws it from what is set here; nothing runs
// while the pointer rests.

/** The panes that catch the light. styles/glass.css has the same list. */
export const PANES =
  ".sidebar, .dock, .search, .window-buttons, .card, .value-box, .banner-box, .inspector, .nav-pill, .layout-pick, .page-actions .button.normal, .play, .dialog, .backdrop-quick, .toast-box";

/** What opens over the page. A dialog comes after the popup in the document, and the topmost dialog last. */
export const FRONT = ".backdrop-quick:popover-open, .dialog[open]";

export interface Light {
  /** Where on the pane it is, in percent of its size. */
  x: number;
  y: number;
  /** How far the nearest edge is from a pointer over the pane, in pixels. */
  near: number;
  /** 0 to 1. */
  strength: number;
}

/** Keep the moving reflection faint, even when the pointer touches an edge. */
const MAX_OPACITY = 0.35;
/** How far the light reaches from the pointer, in pixels. */
const REACH = 180;

/** What a pane gets from a light at x and y. */
export function lightOn({ left, top, width, height }: Pick<DOMRect, "left" | "top" | "width" | "height">, x: number, y: number): Light {
  const inside = (value: number, size: number) => Math.min(size, Math.max(0, value));
  const [atX, atY] = [inside(x - left, width), inside(y - top, height)];
  const away = Math.hypot(x - left - atX, y - top - atY);
  const near = Math.min(atX, atY, width - atX, height - atY);
  return { x: (atX / width) * 100, y: (atY / height) * 100, near, strength: Math.max(0, 1 - (away + near * 0.6) / REACH) ** 2 };
}

/** Milliseconds in which the light gets most of the way to the pointer, and in which it comes and goes. */
const FOLLOW = 75;
const FADE = 160;
/** So long after a click things may still open and move. */
const SETTLE = 700;

export function startLight(signal: AbortSignal): void {
  const root = document.documentElement;
  const still = matchMedia("(prefers-reduced-motion: reduce), (prefers-reduced-transparency: reduce), (forced-colors: active)");
  const shows = () => root.dataset.look === "glass" && root.dataset.animations !== "off" && !still.matches;
  let target: { x: number; y: number } | undefined;
  let [x, y, there] = [0, 0, 0];
  let [frame, last, until] = [0, 0, 0];

  function draw(now: number): void {
    const step = Math.min(50, now - last);
    last = now;
    const on = target && shows();
    if (target) {
      // It comes up where the pointer enters and does not fly in from where it was.
      const part = there < 0.01 ? 1 : 1 - Math.exp(-step / FOLLOW);
      x += (target.x - x) * part;
      y += (target.y - y) * part;
    }
    there += ((on ? 1 : 0) - there) * (1 - Math.exp(-step / FADE));
    const settled = Math.abs(there - (on ? 1 : 0)) < 0.01;
    if (settled) there = on ? 1 : 0;

    // Under a dialog or a popup the page stays dark.
    const front = [...document.querySelectorAll<HTMLElement>(FRONT)].at(-1);
    // All sizes are read before anything is set, so that the window is laid out once.
    const seen = [...document.querySelectorAll<HTMLElement>(PANES)].flatMap((pane) => {
      const box = pane.getBoundingClientRect();
      const visible = box.width > 0 && box.height > 0 && box.bottom > 0 && box.top < innerHeight;
      return visible ? [{ pane, light: lightOn(box, x, y), scale: box.width / pane.offsetWidth }] : [];
    });
    for (const { pane, light, scale } of seen) {
      const strength = (front && !front.contains(pane) ? 0 : MAX_OPACITY * light.strength * there).toFixed(2);
      if (strength === "0.00" && (pane.style.getPropertyValue("--light") || "0.00") === strength) continue;
      pane.style.setProperty("--light", strength);
      pane.style.setProperty("--light-x", `${light.x.toFixed(2)}%`);
      pane.style.setProperty("--light-y", `${light.y.toFixed(2)}%`);
      pane.style.setProperty("--light-near", `${(light.near / scale).toFixed(1)}px`);
    }
    const arrived = !target || Math.hypot(target.x - x, target.y - y) < 0.2;
    frame = settled && arrived && now > until ? 0 : requestAnimationFrame(draw);
  }

  function wake(time = 0): void {
    if (!frame && !there && !(target && shows())) return;
    until = Math.max(until, performance.now() + time);
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(draw);
  }

  const leave = () => ((target = undefined), wake());
  const passive = { passive: true, signal };
  addEventListener("pointermove", ({ clientX, clientY, pointerType }) => pointerType !== "touch" && ((target = { x: clientX, y: clientY }), wake()), passive);
  root.addEventListener("mouseleave", leave, passive);
  addEventListener("blur", leave, passive);
  addEventListener("scroll", () => wake(), { ...passive, capture: true });
  addEventListener("resize", () => wake(), passive);
  addEventListener("click", () => wake(SETTLE), { ...passive, capture: true });
  addEventListener("keyup", () => wake(SETTLE), passive);
  // A press beside a popup removes it, with any button, and only the first one sends a click.
  addEventListener("pointerdown", () => wake(), { ...passive, capture: true });
  // Something can also open or close over the page by itself. These two events do not bubble.
  for (const name of ["toggle", "close"]) addEventListener(name, () => wake(), { ...passive, capture: true });
  still.addEventListener("change", () => wake(), { signal });
  signal.addEventListener("abort", () => cancelAnimationFrame(frame));
}
