"""Generators for gbi_opcode_first (tests/module_diff.py): display-list word stores `X = A | B | 0x01000000;` and look-alikes."""
from . import common

OPS = ["0x01000000", "0x04000000", "0x0F000000", "0xDE000000", "0xFF000000U", "0x01000000u", "0x00FFFFFF", "0x1000000", "0x00000001", "0x0100000", "0x100000000",
       "0x0001000000L", "1", "0xDE00"]
TERMS = ["(n << 12)", "(((v + n) & 0x7F) << 1)", "a", "b->c", "(x ? 1 : 2)", "f(a, b)", "(a || b)", "(a | b)", "((a) | (b)", "c & 3", "0x10", "arg0 << 16"]


def store(rng):
    ops = [rng.choice(TERMS) for _ in range(rng.randint(1, 3))]
    last = rng.choice(OPS) if rng.random() < .9 else rng.choice(TERMS)
    expr = " | ".join(ops + [last])
    if rng.random() < .08:
        expr = expr.replace(" | ", " || ", 1)
    if rng.random() < .08:
        expr = rng.choice(["x ? 1 : 2 | ", "(", "| "]) + expr
    lhs = rng.choice(["gfx[0]", "    *p", "x", "gfx->words.w0", "  d = *gfx", "a == b", "a += 1", "x <= y", "z"])
    asg = rng.choice(["=", "=", "=", "+=", "|=", "==", "!="])
    return rng.choice(["", "    ", "\t", "  "]) + f"{lhs} {asg} {expr};"


def source(rng):
    name = rng.choice(["func_80001234", "foo"])
    lines = [store(rng) if rng.random() < .85 else "    " + common.c_text(rng, 4) for _ in range(rng.randint(1, 14) if rng.random() < .93 else rng.randint(15, 40))]
    if rng.random() < .1:
        lines.insert(0, "    /* x = a | 0x01000000; */")
    return name, f"void {name}(s32 a) {{\n" + "\n".join(lines) + "\n}\n"


def variants(rng):
    name, src = source(rng)
    return [src, name if rng.random() < .96 else "zzz"]


def top_ors(rng):
    return [" | ".join(rng.choice(TERMS + ["", "0x01000000", "( 1", "(1)|"]) for _ in range(rng.randint(0, 4)))]


FUNCTIONS = {"gbi_opcode_first.variants": variants, "gbi_opcode_first.rewrites": variants, "gbi_opcode_first._top_ors": top_ors}
