"""Generators for mips_debug_break (tests/module_diff.py): the combined header and the one chosen by the intrinsics a source names."""
import random

from . import common

NAMES = ["__builtin_mips_write_status_return_spacing", "__builtin_mips_debug_break", "__builtin_mips_live_return_address",
         "__builtin_mips_exchange_fcsr", "__builtin_mips_read_count", "__builtin_mips_read_status", "__builtin_mips_write_compare",
         "__builtin_mips_debug_breaks", "builtin_mips_read_count", "x__builtin_mips_read_count"]


def header_for(rng):
    parts = []
    for _ in range(rng.randint(0, 5)):
        parts.append(rng.choice(NAMES) + rng.choice(["();", "(1);", " ", "\n", "(x)"]) if rng.random() < .6 else common.c_text(rng, 4))
    return ["".join(parts)]


FUNCTIONS = {"mips_debug_break.header": lambda rng: [], "mips_debug_break.header_for": header_for}
