import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { FRONT, lightOn, PANES, startLight } from "../src/theme/light.ts";

const box = { left: 100, top: 100, width: 200, height: 100 };

test("the light is on the edge nearest to the pointer, and weaker the further away that is", () => {
  const above = lightOn(box, 150, 80);
  assert.deepEqual([above.x, above.y, above.near], [25, 0, 0]);
  const corner = lightOn(box, 900, 900);
  assert.deepEqual([corner.x, corner.y, corner.strength], [100, 100, 0]);
  const over = lightOn(box, 200, 150);
  assert.deepEqual([over.x, over.y, over.near], [50, 50, 50]);
  const strengths = [100, 60, 0, -200].map((y) => lightOn(box, 150, y).strength);
  assert.equal(strengths[0], 1);
  assert.deepEqual(strengths, strengths.toSorted((a, b) => b - a));
});

test("Glass draws the light on each pane's edge and keeps it out of the contents", () => {
  const css = readFileSync(new URL("../src/styles/glass.css", import.meta.url), "utf8");
  const rule = css.split(`:is(${PANES}) {`)[1]?.split("\n  }")[0];
  assert.ok(rule, "the selector covers the same panes as startLight");
  assert.match(rule, /& > \* \{\s+--light: 0;/);
  assert.match(rule, /&::before \{[^}]*opacity: var\(--light\);/);
  assert.equal(rule.match(/radial-gradient\(/g).length, 1, "only where the pointer is, with no reflection on the other side");
  assert.match(rule, /mask-image: radial-gradient\(circle at var\(--light-x\) var\(--light-y\),/);
});

/** A window with one pane, and one in each dialog or popup that opens. Frames come when the test says so. */
function open(t, { look = "glass", still = false } = {}) {
  const root = Object.assign(new EventTarget(), { dataset: { look } });
  let sets = 0;
  const makePane = () => {
    const values = new Map();
    const style = { setProperty: (name, value) => (sets++, values.set(name, value)), getPropertyValue: (name) => values.get(name) ?? "" };
    const pane = { values, style, offsetWidth: 200, getBoundingClientRect: () => ({ ...box, right: 300, bottom: 200 }) };
    return Object.assign(pane, { contains: (other) => other === pane });
  };
  const pane = makePane();
  const { values } = pane;
  /** What is open over the page, the topmost last. */
  const over = [];
  let time = 0;
  let next;
  const page = new EventTarget();
  const query = Object.assign(new EventTarget(), { matches: still });
  const stubs = {
    document: { documentElement: root, querySelectorAll: (selector) => (selector === PANES ? [pane, ...over] : selector === FRONT ? [...over] : assert.fail(selector)) },
    matchMedia: () => query,
    innerHeight: 900,
    performance: { now: () => time },
    requestAnimationFrame: (run) => ((next = run), 1),
    cancelAnimationFrame: () => (next = undefined),
    addEventListener: page.addEventListener.bind(page),
  };
  const before = Object.fromEntries(Object.keys(stubs).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]));
  for (const [name, value] of Object.entries(stubs)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  t.after(() => {
    for (const [name, was] of Object.entries(before)) was ? Object.defineProperty(globalThis, name, was) : delete globalThis[name];
  });
  const end = new AbortController();
  startLight(end.signal);
  return {
    root,
    end,
    over,
    /** The system asks for less motion, or no longer does. */
    calm: (matches) => ((query.matches = matches), query.dispatchEvent(new Event("change"))),
    light: (of = pane) => Number(of.values.get("--light") ?? 0),
    /** Opens a dialog or a popup without a click, as the backend's questions do. */
    cover() {
      const front = makePane();
      over.push(front);
      page.dispatchEvent(new Event("toggle"));
      return front;
    },
    uncover: () => (over.pop(), page.dispatchEvent(new Event("close"))),
    at: () => [values.get("--light-x"), values.get("--light-y")],
    sets: () => sets,
    move: (clientX, clientY, pointerType = "mouse") => page.dispatchEvent(Object.assign(new Event("pointermove"), { clientX, clientY, pointerType })),
    send: (name) => page.dispatchEvent(new Event(name)),
    leave: () => root.dispatchEvent(new Event("mouseleave")),
    /** Runs the frames until none is asked for. */
    rest() {
      let frames = 0;
      while (next) {
        const run = next;
        next = undefined;
        time += 16;
        run(time);
        assert.ok(++frames < 200, "it comes to rest");
      }
      return frames;
    },
  };
}

test("the pointer gives a faint reflection at the edge and leaves distant panes dark", (t) => {
  const { move, rest, light } = open(t);
  move(300, 150);
  rest();
  assert.equal(light(), 0.35);
  move(400, 150);
  rest();
  assert.ok(light() > 0 && light() < 0.1, "a hint of light 100 pixels away");
  move(480, 150);
  rest();
  assert.equal(light(), 0);
  assert.deepEqual([470, 480].map((x) => lightOn(box, x, 150).strength > 0), [true, false], "it ends 180 pixels away");
});

test("the light follows the pointer, rests with it and goes out when it leaves the window", (t) => {
  const { move, rest, light, at, leave, sets } = open(t);
  move(150, 90);
  assert.ok(rest() > 5);
  assert.deepEqual(at(), ["25.00%", "0.00%"]);
  assert.ok(light() > 0);
  assert.equal(rest(), 0, "nothing runs while the pointer rests");
  move(300, 150);
  assert.ok(rest() > 5, "a little behind the pointer");
  assert.deepEqual(at().map(parseFloat).map(Math.round), [100, 50]);
  leave();
  rest();
  assert.equal(light(), 0);
  const before = sets();
  move(5000, 5000);
  rest();
  assert.equal(sets(), before, "a pane out of its reach is left alone");
});

test("the light follows what moves under a resting pointer", (t) => {
  const { move, rest, send } = open(t);
  move(150, 90);
  rest();
  send("scroll");
  assert.equal(rest(), 1);
  send("click");
  assert.ok(rest() > 40, "a page or a dialog may be opening");
});

test("no light in another look, with animations off, with reduced motion or from a finger", (t) => {
  for (const [what, prepare] of Object.entries({
    look: () => open(t, { look: "redline" }),
    motion: () => open(t, { still: true }),
    animations: () => {
      const page = open(t);
      page.root.dataset.animations = "off";
      return page;
    },
  })) {
    const page = prepare();
    page.move(150, 90);
    page.send("scroll");
    assert.equal(page.rest(), 0, what);
  }
  const page = open(t);
  page.move(150, 90, "touch");
  assert.equal(page.rest(), 0);
});

test("the light goes out when the look changes, and stops with the window's contents", (t) => {
  const { root, end, move, rest, light } = open(t);
  move(150, 90);
  rest();
  root.dataset.look = "legacy";
  move(160, 90);
  rest();
  assert.equal(light(), 0);
  root.dataset.look = "glass";
  end.abort();
  move(150, 90);
  assert.equal(rest(), 0);
});

test("the light goes out by itself when the system asks for less motion, and comes back after", (t) => {
  const { move, rest, light, calm } = open(t);
  move(150, 90);
  rest();
  const lit = light();
  assert.ok(lit > 0);
  calm(true);
  rest();
  assert.equal(light(), 0);
  calm(false);
  rest();
  assert.equal(light(), lit);
});

test("only the dialog or popup in front has the light, and the page gets it back after", (t) => {
  const { move, rest, light, cover, uncover } = open(t);
  move(150, 90);
  rest();
  const lit = light();
  assert.ok(lit > 0);
  const popup = cover();
  rest();
  assert.deepEqual([light(), light(popup)], [0, lit], "also when the pointer rests");
  const dialog = cover();
  rest();
  assert.deepEqual([light(), light(popup), light(dialog)], [0, 0, lit], "the topmost of two");
  move(160, 90);
  rest();
  assert.deepEqual([light(), light(popup), light(dialog)], [0, 0, lit]);
  uncover();
  rest();
  assert.deepEqual([light(), light(popup)], [0, lit]);
  uncover();
  rest();
  assert.equal(light(), lit);
});

test("the page gets the light back when a press beside the popup removes it", (t) => {
  const { move, rest, light, cover, over, send } = open(t);
  move(150, 90);
  rest();
  const lit = light();
  cover();
  rest();
  assert.equal(light(), 0);
  // The right button sends no click, and a popup that is removed sends no toggle.
  send("pointerdown");
  over.pop();
  rest();
  assert.equal(light(), lit);
});
