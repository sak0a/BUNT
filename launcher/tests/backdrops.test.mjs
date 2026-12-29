import assert from "node:assert/strict";
import { test } from "node:test";
import "./dom.mjs";
import { FactStore } from "../src/state/facts.ts";
import { photos } from "../src/areas/backdrops/facts.ts";
import { bundled, colorsNow, followPick, isComing, known, move, pick, pickedNow, sceneNow, settle } from "../src/areas/backdrops/scene.ts";

const [, other, third] = photos;
const start = { picked: bundled.id, colors: null, glass: 25, blur: 0, brightness: 100, saved: [bundled.id], own: [] };

/** A window whose backend answers when the test says so. */
function open(change = {}) {
  const facts = new FactStore({ backdrops: { ...start, ...change } });
  followPick(facts);
  const calls = [];
  const app = { facts, run: (name, input) => new Promise((answer) => calls.push({ name, input, answer })) };
  const picture = () => sceneNow(facts.known, "Red").picture;
  const arrive = (id) => {
    facts.receive("backdrop", { id, picture: `data:image/jpeg;base64,${id}` });
    facts.receive("backdrops", { ...facts.known.backdrops, picked: id });
  };
  return { app, facts, calls, picture, arrive };
}

test("the bundled picture shows without a backend, and in the colours of the picture", () => {
  const { scene, picture } = sceneNow({}, "Red");
  assert.equal(picture.key, bundled.id);
  assert.match(picture.src, /assets\/ocean-drive\.webp$/);
  assert.equal(picture.soft, undefined);
  assert.deepEqual(scene, { tones: bundled.tones, colors: true, glass: 25, blur: 0, brightness: 100 });
});

test("a theme that was picked before keeps its colours until the player chooses those of the picture", () => {
  assert.equal(colorsNow({}, "red"), "picture");
  assert.equal(colorsNow({}, "Gold"), "theme");
  assert.equal(colorsNow({ backdrops: { ...start, colors: "picture" } }, "Gold"), "picture");
  assert.equal(colorsNow({ backdrops: { ...start, colors: "theme" } }, "Red"), "theme");
});

test("a picked photograph shows small at once, whole when it is there, and never the one before in between", async () => {
  const { app, facts, calls, picture, arrive } = open();
  const done = pick(app, other.id);
  assert.deepEqual([calls[0].name, calls[0].input], ["backdrops.pick", { id: other.id }]);
  assert.ok(isComing(other.id));
  assert.deepEqual([picture().key, picture().soft], [`${other.id} small`, true]);
  assert.deepEqual(sceneNow(facts.known, "Red").scene.tones, other.tones);
  // The answer can be here before the facts.
  calls[0].answer(null);
  await done;
  assert.equal(pickedNow(facts.known), other.id);
  facts.receive("backdrop", { id: other.id, picture: "data:whole" });
  assert.equal(picture().src, "data:whole");
  arrive(other.id);
  assert.equal(isComing(other.id), false);
  assert.equal(picture().key, other.id);
  await pick(app, other.id);
  assert.equal(calls.length, 1, "it is on already");
});

test("a download that fails brings the picture before back, unless another one was picked since", async () => {
  const { app, facts, calls, picture, arrive } = open();
  const first = pick(app, other.id);
  const second = pick(app, third.id);
  calls[0].answer(undefined);
  await first;
  assert.equal(pickedNow(facts.known), third.id);
  calls[1].answer(undefined);
  await second;
  assert.equal(picture().key, bundled.id);
  arrive(bundled.id);
});

test("a slider shows where it is while it moves, and is saved once when it is let go", async () => {
  const { app, facts, calls } = open();
  move({ glass: 40 });
  move({ glass: 60, blur: 10 });
  assert.equal(calls.length, 0);
  assert.deepEqual([known(facts.known).glass, known(facts.known).blur], [60, 10]);
  const done = settle(app);
  assert.deepEqual(calls[0].input, { glass: 60, blur: 10 });
  facts.receive("backdrops", { ...start, glass: 60, blur: 10 });
  calls[0].answer(null);
  await done;
  facts.receive("backdrops", start);
  assert.equal(known(facts.known).glass, 25);
});

test("a picture of the player's that was not measured yet counts as one that can be as bright as any", () => {
  const own = { id: "own-0000000000000001", name: "Mine", look: null };
  const { facts, picture } = open({ own: [own], picked: own.id });
  assert.equal(sceneNow(facts.known, "Red").scene.tones, undefined);
  assert.equal(picture().src, undefined, "nothing to show, so the one before stays");
  facts.receive("backdrop", { id: own.id, picture: "data:mine" });
  assert.equal(picture().src, "data:mine");
});
