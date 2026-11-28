"""Generators for mips_parameters (tests/module_diff.py): a threshold, its negated subtraction and its reciprocal."""
import json

from .mips_templates import itype, rtype


def reciprocal(d, rng):
    """(multiplier, shift) of a signed division by d, or None when no shift keeps it below 2**31."""
    options = [(((1 << (32 + s)) + d - 1) // d, s) for s in range(31)]
    options = [o for o in options if o[0] < 0x80000000]
    return rng.choice(options) if options else None


def build(rng, d, reg, with_recip, with_neg):
    ws = [itype(10, 4, 2, d)]
    if with_recip:
        r = reciprocal(d, rng)
        if r is None:
            return None
        m, s = r
        ws += [itype(15, 0, reg, m >> 16), itype(13, reg, reg, m & 0xffff), rtype(0, reg, reg, 3, s)]
    if with_neg:
        ws.append(itype(9, 5, 5, -d))
    return ws


def scale_changes(rng):
    big = rng.random() < .8
    old = rng.randint(2, 40) if rng.random() < .9 else rng.choice([1, 32767, 32768, 5000])
    new = rng.randint(2, 40) if rng.random() < .9 else rng.choice([1, 32767, 32768, 5000])
    reg = rng.choice([8, 9, 3])
    wr, wn = rng.random() < .85, rng.random() < .85
    left = build(rng, old, reg, wr, wn)
    right = build(rng, new, reg, wr, wn)
    if left is None or right is None:
        left = right = [itype(10, 4, 2, 3)]
    pre = [rng.getrandbits(32) | 1 for _ in range(rng.choice([0, 0, 1]))]
    post = [rng.choice([0, 0x03e00008, itype(35, 4, 2, 0)]) for _ in range(rng.randint(0, 3))]
    left, right = pre + left + post, pre + right + post
    if rng.random() < .2:  # a second, unrelated difference
        k = rng.randrange(len(right))
        right[k] ^= rng.choice([1, 0x20, 0x10000, 1 << 21])
    if rng.random() < .15 and len(left) > 3:  # a local jump and a moved one
        k = rng.randrange(len(left))
        t = rng.randrange(len(left))
        left[k] = 2 << 26 | ((0x80001000 + 4 * t) >> 2) & 0x3ffffff
        right[k] = 2 << 26 | ((0x80002000 + 4 * (t + rng.choice([0, 0, 1]))) >> 2) & 0x3ffffff
    if rng.random() < .1:  # a second threshold
        left.append(itype(10, 6, 2, 9))
        right.append(itype(10, 6, 2, 12))
    order = "big" if big else "little"
    pack = lambda ws: b"".join((w & 0xffffffff).to_bytes(4, order) for w in ws)
    if rng.random() < .03:
        right = right[:-1]
    fa = {"target": pack(left), "relocs": rng.choice([None, "", "[]", json.dumps([[4 * rng.randrange(len(left)), 4, "x"]])]) if rng.random() < .3 else None,
          "vram": rng.choice([0x80001000, 0x80001000, None])}
    fb = {"target": pack(right), "relocs": None, "vram": rng.choice([0x80002000, 0x80002000, 0x80001000, None])}
    if rng.random() < .05:
        fa["target"] = rng.choice([None, b""])
    return [fa, fb, big]


FUNCTIONS = {"mips_parameters.scale_changes": scale_changes}
