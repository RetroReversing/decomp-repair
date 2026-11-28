"""Generators for operand_focus (tests/module_diff.py)."""
import random
from . import common


class SetList(list):
    """An evidence set the diff encoder can write as a list."""
    def __rand__(self, other):
        return set(other) & set(self)

    def __and__(self, other):
        return set(self) & set(other)


MNEMONICS = ["lw", "sw", "addiu", "lbu", "mov", "nop", "ldr"]
OFFS = ["0x10", "16", "-8", "-0x20", "0", "0x0", "4", "0x7fff", "20"]


def asm_text(rng):
    parts = []
    for _ in range(rng.randint(0, 3)):
        parts.append(rng.choice(MNEMONICS) + " $t0, " + rng.choice(OFFS) + rng.choice(["($sp)", "($a0)", "(", ""]) +
                     (" x" + rng.choice(OFFS) + "(" if rng.random() < .2 else ""))
    return rng.choice(["", " "]).join(parts) if rng.random() < .9 else rng.choice(["", "foo_1(", "a1(2)"])


def row(rng):
    r = rng.random()
    if r < .04:
        return rng.choice([[" ", "x"], [" ", "a", "b", "c"], ["a", None, "b"], [" ", ["x"], "y"], None])
    return [rng.choice([" ", " ", "+", "-", "~"]), asm_text(rng), asm_text(rng)]


def offsets(rng):
    if rng.random() < .05:
        return [rng.choice([None, []])]
    return [[row(rng) for _ in range(rng.randint(0, 5))]]


def weight(rng):
    pieces = ["a", "x", "+", "+ 0x10", "+0x20", "+ (16)", "+( 8 )", "+ 0", " + 4", "+0x7fff", "+ 12x", "+ 0x", "- 4", "* 0x20", "+16", "+ 20 ", "+ 4.5"]
    text = "".join(rng.choice(pieces) + rng.choice(["", " ", ";", ")"]) for _ in range(rng.randint(0, 6)))
    pool = [16, 32, 8, 0, 4, 0x7fff, 20, 12, 5]
    return [text, SetList(rng.sample(pool, rng.randint(0, 5)))]


FUNCTIONS = {"operand_focus.offsets": lambda rng: offsets(rng), "operand_focus.weight": weight}
