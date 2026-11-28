"""Generators for mips_status (tests/module_diff.py); the case builder is mips_compare's."""
from .mips_compare import leaf_case

WORDS = [0x40026000, 0x03e00008, 0]
NEAR = [[0x40024800, 0x03e00008, 0],[0x40026000, 0x03e00008, 0, 0]]


def candidate(rng):
    return leaf_case(rng, WORDS, NEAR)


FUNCTIONS = {"mips_status.header": lambda rng: [], "mips_status.candidate": candidate}
