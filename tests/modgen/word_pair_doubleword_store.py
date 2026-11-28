"""Generators for word_pair_doubleword_store (tests/module_diff.py): paired word stores of a constant, in m2c's four spellings."""
from . import common

BASES = ["D_800BD2B8", "arg0", "obj->list", "a.b.c", "x -> y", "p"]
WORDS = ["s32", "u32", "int", "M2C_UNK", "unsigned int", "unsigned", "s16"]
CONSTS = ["0", "0", "1", "0x7FFFFFFF", "0x80000000", "0x10", "5", "0x0", "00", "010"]


def store(rng, kind, base, off, const, word):
    if kind == "field":
        return f"M2C_FIELD({base}, {word} *, {off}) = {const};"
    if kind == "plus":
        return f"*({word} *)({base} + {off}) = {const};"
    if kind == "deref":
        return f"*({word} *){base} = {const};"
    return f"(({word} *){base})[{off // 4}] = {const};"


def pair(rng):
    base, word = rng.choice(BASES), rng.choice(WORDS[:5] if rng.random() < .9 else WORDS)
    const = rng.choice(CONSTS) if rng.random() < .15 else rng.choice(CONSTS[:6])
    kind = rng.choice(["field", "plus", "deref", "index"])
    off = rng.choice([0, 0, 8, 16, 4, 24, 12])
    if kind == "deref":
        off = 0
    first = store(rng, kind, base, off, const, word)
    k2 = kind if kind != "deref" else rng.choice(["field", "plus", "index"])
    base2 = base if rng.random() < .9 else rng.choice(BASES)
    const2 = const if rng.random() < .9 else rng.choice(CONSTS[:6])
    off2 = off + 4 if rng.random() < .9 else off + 8
    if k2 == "deref":
        off2 = 4
    second = store(rng, k2, base2, off2, const2, word)
    if kind == "deref" and k2 == "index":
        second = store(rng, "index", base2, 4, const2, word)
    sep = rng.choice(["\n    ", " ", "\n", "  /* c */  ", "\n#define X 1\n", " // c\n    ", " x = 1; "])
    return first + sep + second


def source(rng):
    out = []
    for _ in range(rng.randint(1, 3)):
        out.append(rng.choice(["    ", ""]) + (pair(rng) if rng.random() < .85 else common.c_text(rng, 3)))
    return "\n".join(out)


ASM = ["sw $v0, 0($a0)\nsw $v1, 4($a0)", "sw $zero, 0($a0)\nsw $zero, 4($a0)", "sw $v0, 0($a0)\nsw $v0, 4($a0)", "sw $v0, ($a0)\nsw $v1, 0x4($a0)",
       "sw $a2, -4($sp)\nsw $a3, 0($sp)", "lw $v0, 0($a0)", "sw $v0, 010($a0)\nsw $v1, 4($a0)", "sw $v0, 8($a0)\nsw $v1, 4($a1)"]


def variants(rng):
    asm = rng.choice([None, None, None, rng.choice(ASM), ""])
    return [source(rng), rng.choice([None, "f"]), asm]


FUNCTIONS = {"word_pair_doubleword_store.variants": variants}
