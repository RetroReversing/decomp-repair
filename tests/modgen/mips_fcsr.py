"""Generators for mips_fcsr (tests/module_diff.py); the case builder is mips_compare's."""
from .mips_compare import leaf_case

WORDS = [0x4442F800, 0x44C4F800, 0x03e00008, 0]
NEAR = [[0x4442F800, 0x44C4F800, 0x03e00008, 0],[0x4442F800, 0x44C4F800, 0x03e00008]]


def candidate(rng):
    if rng.random() < .3:  # one decoded field altered, to fail each field test in turn
        words = list(WORDS)
        i, lo, width = rng.choice([(0, 26, 6), (0, 21, 5), (0, 16, 5), (0, 11, 5), (0, 0, 11), (1, 26, 6), (1, 21, 5), (1, 16, 5), (1, 11, 5), (1, 0, 11), (2, 0, 32), (3, 0, 32)])
        words[i] = (words[i] ^ (rng.randint(1, (1 << width) - 1) << lo)) & 0xFFFFFFFF
        return leaf_case(rng, words)
    return leaf_case(rng, WORDS, NEAR)


FUNCTIONS = {"mips_fcsr.header": lambda rng: [], "mips_fcsr.candidate": candidate}
