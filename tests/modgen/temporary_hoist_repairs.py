"""Generators for temporary_hoist_repairs (tests/module_diff.py): small typed functions (the module's own tests' shapes:
repeated sub-expressions, runs across statements with stores/calls/clobbers, nested blocks with declarations, chains for
pair holding, float literals and constant-address loads, volatile and address-taken names, && / ?: guards)."""
import random

HEADERS = ["", "u32 D;\n", "extern s32 g;\n", "volatile s32 v;\n", "#define M2C_DEFINES\nextern s32 D_801002B8;\n"]
SUB = ["a + b", "(a + b) * 3", "a << 2", "i * 0xC", "p[1] + 1", "*p", "-a", "~b", "(u8)a", "o[1]", "D + 0xFFFC", "g + 1", "v + 1",
       "*(f32 *) 0x218680", "0.0f", "a & 0xFF", "a % 5", "(a + b) & c", "q->x", "s.y + 1", "arr[i] + 1", "b / 3", "a - b"]
LHS = ["o[0]", "o[1]", "o[2]", "a", "b", "*p", "arr[0]", "s.y", "q->x", "t"]


def expr(rng, depth=0):
    r = rng.random()
    s = rng.choice(SUB)
    if depth > 1 or r < .35:
        return s
    if r < .6:
        return f"({s}) {rng.choice(['*', '+', '-', '&', '|'])} {expr(rng, depth + 1)}"
    if r < .7:
        return f"{s} {rng.choice(['*', '+'])} {rng.choice(['a', 'b', 'c', '7'])}"
    if r < .8:
        return f"f({s}, {expr(rng, depth + 1)})"
    if r < .88:
        return f"{rng.choice(['a', 'p'])} && {s} > 1"
    if r < .94:
        return f"a ? {s} : {expr(rng, depth + 1)}"
    return f"a + b + c + {s}" if rng.random() < .5 else f"{s} + {s}"


def stmt(rng, depth=0):
    r = rng.random()
    if r < .5:
        return f"{rng.choice(LHS)} = {expr(rng)};"
    if r < .6:
        return f"return {expr(rng)};"
    if r < .66:
        return f"use({expr(rng)}, {rng.choice(['a', 'b'])});"
    if r < .72:
        return rng.choice(["a = 0;", "b = c;", "p[1] = 9;", "o[0] = 3;", "a++;", "s.y = 2;", "t = f(a);", "lbl: a = 1;", "q->x = 4;"])
    if r < .85 and depth < 2:
        inner = "\n".join("    " + stmt(rng, depth + 1) for _ in range(rng.randint(1, 3)))
        decl = "    s32 j;\n" if rng.random() < .5 else ""
        return f"if ({expr(rng) if rng.random() < .5 else 'c'}) {{\n{decl}{inner}\n  }}"
    if r < .9:
        return f"if ({expr(rng)}) {rng.choice(['a = 1;', 'return 0;'])}"
    return f"{rng.choice(['x', 'a'])} = {rng.choice(['a', 'b', 'c', '(a & 7)', 'a'])} + {rng.choice(['b', 'D', '(i << 4)'])} + {rng.choice(['0x300', 'c', '1'])};"


def args(rng):
    ty = rng.choice(["s32", "s32", "u32", "u16", "f32"])
    params = f"{ty} a, {rng.choice([ty, 's32'])} b, s32 c, s32 i, s32 *p, s32 *o, E *q"
    loc = rng.choice(["", "  s32 t;\n", "  s32 t;\n  s32 arr[4];\n  E s;\n", "  s32 t;\n  E s;\n  s32 arr[4];\n  s32 x;\n"])
    if "arr" not in loc and rng.random() < .3:
        loc += "  s32 arr[4];\n"
    if rng.random() < .15:
        loc += "  s32 tmpv;\n"
    body = "\n".join("  " + stmt(rng) for _ in range(rng.randint(1, 5)))
    pre = "typedef struct E { s32 x; s32 y; } E;\n"
    src = f"{pre}{rng.choice(['void', 's32'])} func({params})\n{{\n{loc}{body}\n}}\n"
    if rng.random() < .1:
        src = src.replace("\n", " ")
    if rng.random() < .1:
        src = src.replace("temp", "tmp")
    out = [src, "func" if rng.random() < .96 else "other", rng.choice(HEADERS)]
    if rng.random() < .1:
        out.append(rng.choice([32, 16, None]))
    return out


FUNCTIONS = {"temporary_hoist_repairs.variants": args}
