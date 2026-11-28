"""Shared pieces of the wave 5-L generators: function wrappers and assembly-row noise."""
from . import common

NOISE = ["    " + x for x in ["x = 1;", "y = x + 2;", "foo(x);", "bar = baz;", "return;", "s32 q;", "/* c */"]]


def wrap(rng, name, body, pre="", ret="void", args="s32 arg0"):
    brace = rng.choice([" {", "\n{", " {\n"])
    text = f"{pre}{ret} {name}({args}){brace}\n{body}\n}}\n"
    if rng.random() < .03:
        text = text[:-3]
    return text


def pick(rng, *names):
    return rng.choice(names)


def maybe(rng, p, a, b=""):
    return a if rng.random() < p else b


def noise(rng, n=None):
    return [rng.choice(NOISE) for _ in range(rng.randint(0, 3) if n is None else n)]


ASM_NOISE = ["lw $v0, 0($a0)", "sw $v0, 4($a0)", "addiu $sp, $sp, -24", "jr $ra", "nop", "lui $at, 0x8010", "slt $v0, $a0, $a1",
             "addiu $v0, $v0, 0x10", "andi $v0, $v0, 0xFF", "ori $a1, $a1, 0x7f"]

FUNCTIONS = {}
