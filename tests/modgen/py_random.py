"""Generator for py_random (tests/module_diff.py): `random.Random(f"{seed}:{name}").uniform(1.0, 2.0)` as its float bits."""
import random
import struct

NAMES = ["a", "b", "o", "v_a", "x", "*(f32 *)(p + 4)", "__L0", "tmp", "wide_ünï", "", "0123456789" * 7]


def bits(seed):
    return struct.unpack("<Q", struct.pack("<d", random.Random(seed).uniform(1.0, 2.0)))[0]


def args(rng):
    return [f"{rng.choice([1, 2, 3, 40, 7000])}:{rng.choice(NAMES)}{rng.choice(['', str(rng.randrange(1000))])}"]


FUNCTIONS = {"py_random.uniform": args}
WRAPPERS = {"py_random.uniform": bits}
