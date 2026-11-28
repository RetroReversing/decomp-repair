"""Generators for mips_status_return_spacing (tests/module_diff.py); the case builder is mips_compare's."""
from .mips_compare import leaf_case

WORDS = [0x40846000, 0, 0x03e00008, 0]
NEAR = [[0x40845800, 0, 0x03e00008, 0],[0x40846000, 0x03e00008, 0]]


def candidate(rng):
    return leaf_case(rng, WORDS, NEAR)


FUNCTIONS = {"mips_status_return_spacing.header": lambda rng: [], "mips_status_return_spacing.candidate": candidate}
