"""Generators for mips_references (tests/module_diff.py): MIPS words with lui/addiu/ori pairs, branches, jumps and delay slots."""
import random

from decomprepair import mips_references

REGS = [2, 4, 5, 8, 9, 16, 29, 31]


def word(rng, n):
    r = lambda: rng.choice(REGS)
    k = rng.random()
    if k < .2:
        return (15 << 26) | (r() << 16) | rng.getrandbits(16)  # lui
    if k < .4:
        return (rng.choice([9, 13]) << 26) | (r() << 21) | (r() << 16) | rng.getrandbits(16)  # addiu / ori
    if k < .5:
        return (rng.choice([4, 5, 6, 7, 20, 21, 22, 23]) << 26) | (r() << 21) | (r() << 16) | (rng.randrange(-3, n + 2) & 0xffff)
    if k < .55:
        return (1 << 26) | (r() << 21) | (rng.choice([0, 1, 16, 17]) << 16) | (rng.randrange(-3, n + 2) & 0xffff)
    if k < .6:
        return (17 << 26) | (rng.choice([8, 8, 4]) << 21) | (rng.randrange(-3, n + 2) & 0xffff)
    if k < .7:
        return (rng.choice([2, 3]) << 26) | (rng.getrandbits(26) if rng.random() < .3 else rng.randrange(0, n + 4))
    if k < .76:
        return (r() << 21) | (r() << 11) | rng.choice([8, 9, 0x21, 0x25, 0x2a, 0x18])  # jr, jalr, addu...
    if k < .88:
        return (rng.choice([0x23, 0x2b, 0x20, 0x24, 0x25, 0x21, 0x31, 0x35]) << 26) | (r() << 21) | (r() << 16) | rng.getrandbits(16)
    if k < .93:
        return 0
    if k < .96:
        return (17 << 26) | (rng.choice([0, 2, 4, 6, 16]) << 21) | (r() << 16) | rng.getrandbits(11)
    return rng.getrandbits(32)


def cases(rng):
    n = rng.randint(1, 24)
    big = rng.random() < .7
    order = "big" if big else "little"
    image = b"".join(word(rng, n).to_bytes(4, order) for _ in range(n))
    if rng.random() < .1:
        image += bytes(rng.randrange(256) for _ in range(rng.randint(1, 3)))
    start = rng.choice([0, 0, 0, 4, 8]) if len(image) > 8 else 0
    end = rng.choice([len(image), len(image), len(image) - 4, len(image) - 1]) if len(image) > 4 else len(image)
    vram = rng.choice([0, 0x80000000, 0x80010000, 0x8001fff0, 0x0ffffff0, 0x1000])
    return [image, start, end, vram, big]


def python(image, start, end, vram, big_endian):
    return list(mips_references.references(image, start, end, vram, big_endian=big_endian))


cases.python = python
FUNCTIONS = {"mips_references.references": cases}
