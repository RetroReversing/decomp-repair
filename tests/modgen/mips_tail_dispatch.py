"""Generators for mips_tail_dispatch (tests/module_diff.py). The real functions take bytes, a keyword-only vram and return a
dict, so each generator carries `.python`: a wrapper that calls them with bytes and answers a tuple (register, zero, nonzero, advice)."""
from decomprepair import mips_tail_dispatch as real


def python_read(code, big_endian, vram):
    ev = real.read(bytes(code), big_endian, vram=vram)
    return None if ev is None else (ev["condition_register"], ev["zero_target"], ev["nonzero_target"], ev["advice"])


def word(value, big):
    return list(value.to_bytes(4, "big" if big else "little"))


def read(rng):
    big = rng.random() < .7
    vram = rng.choice([0, 0x80001000, 0x80100000, 0x1000, 0x8fffffe0, 0x20, 0xfffffff0, 0x80001002, -16, 0x123456780, 0x80000000])
    reg = rng.choice([4, 5, 6, 7, 4, 5, 6, 7, 3, 8])
    branch = (5 << 26) | (reg << 21) | 3
    if rng.random() < .08:
        branch |= rng.choice([1 << 16, 1, 4, 0])
    if rng.random() < .05:
        branch = (4 << 26) | (reg << 21) | 3
    j0 = (2 << 26) | rng.randrange(1 << 20) << 2 >> 2
    j1 = (2 << 26) | rng.randrange(1 << 20)
    words = [branch, 0, j0, 0, j1, 0]
    if rng.random() < .12:
        words[rng.choice([1, 3, 5])] = rng.choice([0x00000000 | 1, 0x27bdfff8])
    if rng.random() < .1:
        words[rng.choice([2, 4])] = rng.choice([0x0c000000, 0x03e00008, 0])
    if rng.random() < .1:  # both jumps to the same target, or into the function itself
        words[4] = words[2] if rng.random() < .5 else (2 << 26) | (((vram + 8) & 0x0fffffff) >> 2)
    if rng.random() < .1:
        words[2] = (2 << 26) | (((vram + 12) & 0x0fffffff) >> 2)
    code = []
    for w in words:
        code += word(w, big)
    if rng.random() < .05:
        code = code[:rng.randint(0, 23)] + ([0] if rng.random() < .5 else [])
    if rng.random() < .05:
        big = not big
    return [code, big, vram]


read.python = python_read


def message(rng):
    return [rng.choice(["a0", "a1", "a2", "a3", "a9"])]


message.python = lambda reg: real.message({"condition_register": reg})
FUNCTIONS = {"mips_tail_dispatch.read": read, "mips_tail_dispatch.message": message}
