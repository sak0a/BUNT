"""Rules of the synthetic light loop, an evaluator for them and the inputs. No GPU code involved.

The evaluator never computes an address. It takes the logical values, and layout() alone decides where they lie in
memory, with poison everywhere else. A shader that reads a wrong place returns a wrong picture.

One group shades one tile of 8 x 4 pixels. Tile word: x in bits 0-7, y in 8-15 (in tiles), lights in 16-20.
A lane outside the picture or with bit 5 of its pixel word set stores nothing. The others hold LIVE dwords made from
the pixel word and visit at most min(lights, pixel bits 0-4) lights of the tile's list. A light whose mask (its last
dword) lacks bit (pixel bits 8-10) is passed over. A visited light changes every live dword: it mixes each of the N
constants (0 where LIVE is larger) and one of its own dwords into them, then runs (light dword 0 xor pixel) bits 16-18
shadow steps. Then a lane may leave and store nothing (light mask bit 31 with an odd live dword 0), or stop and store
(pixel bit 6 with a matching nibble). The picture receives a hash of the live dwords, the lights passed and the lights visited. With PAIR each step also
multiplies by constant N - 1 - k, made odd.

Not exercised: the clamp of byte offsets near 2^31, which would need a view of that size.
"""
import random
import struct

M = 0xffffffff
POISON = 0xdeadbeef
PASSES, LAST_VIEW, RAW_VIEW, RAW = 31, 1023, 1000, -1
ENDPOINTS = (0, M, 0x80000000, 1, 0x80000001, 0x007fffff, 0x7f7fffff, 0x7f800000, 0xff800000, 0x7f800001,
             0x7fc00000, 0xffc00001)
OUTCOMES = ("beside", "below", "skipped", "unlit", "complete", "stopped", "aborted")


def turn(x, by):
    return ((x << by) & M) | x >> (32 - by)


def shade(pixel, lights, constants, n, live, tally, wrong=0, pair=0):
    """The two dwords a lane stores, or None. constants[p] is the N dwords in force at light p."""
    if pixel >> 5 & 1:
        tally["skipped"] += 1
        return None
    state = [((pixel ^ i * 0x9e3779b9 & M) * 0x85ebca6b + i) & M for i in range(live)]
    outcome, seen, visited = "complete" if pixel & 31 and lights else "unlit", 0, 0
    for light in lights[:pixel & 31]:
        k = constants[seen]
        if not light[3] >> (pixel >> 8 & 7) & 1:
            seen += 1
            continue
        visited += 1
        for i in range(max(n, live)):
            value, by = (k[i], k[n - 1 - i] | 1 if pair else 1) if i < n else (0, 1)
            mixed = turn(state[i % live] ^ value, (7 * i + wrong) % 32 // 2 * 2 + 1)
            state[i % live] = (mixed * by + light[i % 4]) & M
        steps = (light[0] ^ pixel) >> 16 & 7
        tally["shadow", steps] = tally.get(("shadow", steps), 0) + 1
        for j in range(steps):
            state[0] = ((turn((state[0] + k[0]) & M, 11) ^ state[-1]) * 0x9e3779b1 + k[n - 1] + j) & M
        state[-1] ^= state[0]
        if light[3] >> 31 and state[0] & 1:
            tally["aborted"] += 1
            return None
        if pixel >> 6 & 1 and state[0] & 15 == pixel >> 28:
            outcome = "stopped"
            break
        seen += 1
    tally[outcome] += 1
    result = pixel
    for s in state:
        result = (turn(result ^ s, 13) * 5 + s) & M
    return result, seen << 16 | visited


class Case:
    """Logical input. Every field has a plain default, so a test changes only what it is about."""

    def __init__(self, seed, n=32, live=16, step=0, pair=0):
        self.rng = r = random.Random(seed)
        self.n, self.live, self.step, self.pair = n, live, step, pair
        self.tiles_x, self.tiles_y, self.row = 4, 3, 4
        self.width, self.height, self.first = 32, 12, 0
        self.table, self.words, self.shift = (0x400, 0x2400), {}, {}
        self.constant = lambda: r.getrandbits(32)
        self.light_count = lambda: r.choice((0, 0, 1, 3, 9, 31))
        self.pixel = lambda: r.getrandbits(32) & ~32 if r.random() > .1 else r.getrandbits(32) | 32
        self.light = lambda: [r.getrandbits(32), r.getrandbits(32), r.getrandbits(32),
                              r.getrandbits(8) | (r.random() < .04) << 31]
        self.split = 0                  # lanes from here on read other constants: the address is not uniform
        self.valid_passes = PASSES      # the constants of later lights do not exist
        self.guard = False              # the bytes after the constants cannot be read, see vk.cpp

    def build(self):
        self.tiles = [(x, y, self.light_count()) for y in range(self.tiles_y) for x in range(self.tiles_x)]
        self.rng.shuffle(self.tiles)
        # The rows below the picture hold words that would be shaded if a lane forgot the edge.
        self.pixels = [self.pixel() for _ in range(self.width * self.height)]
        self.pixels += [self.rng.getrandbits(32) & ~32 for _ in range(self.width * 4)]
        self.lights = [self.light() for _ in range(64)]
        self.lists = [[self.rng.randrange(64) for _ in range(PASSES)] for _ in self.tiles]
        # Rows of four dwords, dealt to four views, 48 bytes apart, and STEP rows further for each light.
        self.places = [[(k // 4 % 4, k // 16 * 48 + k % 4 * 4 + p * self.step * 16) for k in range(self.n)]
                       for p in range(PASSES)]
        self.memory = [{at: self.constant() for row in self.places[:self.valid_passes] for at in row}
                       for _ in range(2)]
        return self

    def constants(self, lane):
        memory = self.memory[1 if self.split and lane >= self.split else 0]
        return [[memory.get(at) for at in row] for row in self.places]

    def expected(self, wrong=0):
        tally = dict.fromkeys(OUTCOMES, 0)
        picture = [(POISON, POISON)] * ((self.width + 8) * (self.height + 8))
        sets = [self.constants(0), self.constants(31)]
        for (x, y, count), chosen in zip(self.tiles, self.lists):
            lights = [self.lights[i] for i in chosen[:count]]
            for lane in range(32):
                px, py = x * 8 + lane % 8, y * 4 + lane // 8
                if px >= self.width or py >= self.height:
                    tally["beside" if px >= self.width else "below"] += 1
                    continue
                k = sets[1 if self.split and lane >= self.split else 0]
                stored = shade(self.pixels[py * self.width + px], lights, k, self.n, self.live, tally, wrong, self.pair)
                if stored:
                    picture[py * (self.width + 8) + px] = stored
        return b"".join(struct.pack("<2I", *p) for p in picture), tally

    def write(self, folder, name):
        """Lay the values out and write the harness input. Returns the case file."""
        x, y = self.table
        first = {"k0": 0x40, "k1": 0x1b0, "k2": 0x94, "k3": 0x210}
        entry = {"k0": x + 0xa0, "k1": x + 0xca0, "k2": y + 0x20, "k3": y + 0x260, "tile": y + 0xe0,
                 "pixel": y + 0x120, "bias": y + 0x160, "list": y + 0x1a0, "light": y + 0x1e0, "target": y + 0x2a0}
        jump = 0x1000
        content = {"tile": {}, "list": {}, "pixel": dict(enumerate(self.pixels)),
                   "light": dict(enumerate(w for light in self.lights for w in light)),
                   "bias": {i: jump if self.split and i >= self.split else 0 for i in range(32)}}
        for i, ((tx, ty, count), chosen) in enumerate(zip(self.tiles, self.lists)):
            at = self.first + i % self.tiles_x + i // self.tiles_x * self.row
            content["tile"][at] = count << 16 | ty << 8 | tx
            content["list"].update({at * 32 + j: v for j, v in enumerate(chosen)})
        plan = [(view, 0, content.get(view)) for view in entry]
        plan += [(view, 1, None) for view in first] if self.split else []

        files, records, lists, shifts, raw = {}, [], {}, {}, bytearray()
        for number, (view, bank, words) in enumerate(plan):
            word = self.words.get(view, 20 + number)
            lists[(entry[view] + bank * jump) >> 5] = word
            if view == "target":
                size = self.width + 8, self.height + 8
                files[f"{name}.target"] = struct.pack("<2I", POISON, POISON) * (size[0] * size[1])
                records.append(f"storage {word} 2d rg32ui {size[0]} {size[1]} 1 1 {name}.target {name}.out")
                continue
            if words is None:
                words = {first[view] + at >> 2: v for (number_, at), v in self.memory[bank].items()
                         if number_ == int(view[1])}
            size, move, window = max(words, default=0) + 1, 0, ""
            if word == RAW:                                 # a 16 byte base inside the view of the whole heap
                raw += b"\xde" * (-len(raw) % 256 + 256)
                lists[(entry[view] + bank * jump) >> 5] = 1 << 31 | len(raw) >> 4
            elif view not in ("k1", "k3"):                  # the other views add the shift of their word
                shift = self.shift.get(view, 0)
                if self.guard and view in first:
                    size = size if words else 1024
                    shift = -4 * size % 4096 if words else 4096
                    window = " 65536"
                shifts[word] = shift
                move = shift // 4 if shift + 0x40 <= M else 0       # an offset past 2^32 drops the shift
            data = [POISON] * (size + move if window and words else size + 64 + move * (not window))
            if window and not words:
                data = [POISON] * 1024                      # nothing exists: every read lands behind the page
            for i, v in words.items():
                data[i + move] = v
            blob = struct.pack(f"<{len(data)}I", *data)
            if word == RAW:
                raw += blob
            else:
                files[f"{name}.{bank}{view}"] = blob
                records.append(f"raw {min(word, LAST_VIEW)} {name}.{bank}{view}{window}")
        if raw:
            files[f"{name}.raw"] = bytes(raw) + b"\xde" * 256
            records.append(f"raw {RAW_VIEW} {name}.raw")
        for binding, table, least in ((252, lists, 0), (253, shifts, LAST_VIEW)):
            values = [table.get(i, POISON if binding == 252 else 0) for i in range(max(least, *table) + 1)]
            files[f"{name}.{binding}"] = struct.pack(f"<{len(values)}I", *values)
            records.append(f"list {binding} {name}.{binding}")
        push = (self.width, self.height, 0, self.row, x, y, 0, self.first)
        records += ["push " + " ".join(map(str, push)), f"dispatch {self.tiles_x} {self.tiles_y} 1"]
        for file, blob in files.items():
            (folder / file).write_bytes(blob)
        path = folder / f"{name}.case"
        path.write_text("\n".join(records) + "\n")
        return path


def cases(n, live, step=0, pair=0):
    """name -> Case. Together they reach every outcome of a lane and every shadow count, checked in run.py."""
    out = {}

    def add(name, **changes):
        c = Case(f"{name} {n} {live} {step}", n, live, step, pair)
        for key, value in changes.items():
            setattr(c, key, value(c.rng) if callable(value) and key not in ("constant", "light_count", "pixel", "light")
                    else value)
        out[name] = c.build()
        return c
    r = random.Random(n * 1000 + live)
    bits = r.getrandbits
    add("sparse")
    add("empty", light_count=lambda: 0)
    add("dense", light_count=lambda: 31, pixel=lambda: bits(32) & ~0x60 | 31)
    add("edges", width=29, height=10, tiles_x=5, tiles_y=3, row=5)
    add("endpoints", constant=lambda: r.choice(ENDPOINTS))
    add("clamp", words={"k0": LAST_VIEW + 77, "k3": RAW}, shift={"k0": 12})
    add("constant_clamp", words={"k1": 1 << 30 | 5})       # past the last view, and not the flag of the raw view
    add("raw", words={"k1": RAW, "k3": RAW})
    add("layout", table=(0x1240, 0x5e60), row=7, first=9, shift={"k0": 4, "k2": 0xfffffff0, "tile": 8, "pixel": 12,
                                                                "list": 252, "light": 4})
    add("unshadowed", light=lambda: [bits(16), bits(32), bits(32), bits(8)], pixel=lambda: bits(16) & ~32)
    add("shadowed", light=lambda: [bits(16) | 7 << 16, bits(32), bits(32), bits(8)], pixel=lambda: bits(16) & ~32)
    add("exits", light_count=lambda: 31, pixel=lambda: bits(32) & ~32 | 31 | 64,
        light=lambda: [bits(32), bits(32), bits(32), bits(8) | (r.random() < .2) << 31])
    return out
