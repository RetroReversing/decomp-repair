"""Generators for expression_recipes (tests/module_diff.py): m2c-style statements, edit pairs, and recipes learned from them."""
import random

from decomprepair import expression_recipes as ER

VARS = ["a", "b", "temp_v0", "arg0", "var_a1", "D_80001000", "x"]
TYPES = ["s32", "u32", "u8", "s16", "int", "unsigned"]
OPS = ["+", "-", "*", "&", "|", "<<", ">>", "==", "<"]


def expr(rng, depth=0):
    r = rng.random()
    if depth > 2 or r < .4:
        return rng.choice(VARS + [str(rng.choice([0, 1, 4, 8, 0xFF])), "0x10"])
    if r < .6:
        return f"({rng.choice(TYPES)}) {expr(rng, depth + 1)}"
    if r < .65:
        return f"{rng.choice(['func_80002000', 'foo'])}({expr(rng, depth + 1)})"
    if r < .7:
        return f"~{expr(rng, depth + 1)}"
    return f"({expr(rng, depth + 1)} {rng.choice(OPS)} {expr(rng, depth + 1)})"


STMTS = ["{v} = {e};", "if ({e}) {{", "return {e};", "{v} += {e};", "f({e}, 1);", "{v} = {e}; // c", "{v} = {e}; /* c */", "x[{e}] = 1;"]


def stmt(rng, e=None, shape=None):
    e = e or expr(rng)
    return (shape or rng.choice(STMTS)).format(v=rng.choice(VARS), e=e)


def mutate(rng, e):
    """A small edit of an expression: a cast added/removed, operands swapped, an operator changed."""
    r = rng.random()
    if r < .3:
        return f"({rng.choice(TYPES)}) {e}"
    if r < .5 and e.startswith("("):
        return e.replace(" + ", " - ", 1)
    if r < .7:
        parts = e.split(" ")
        rng.shuffle(parts)
        return " ".join(parts)
    if r < .8:
        return e + " + 1"
    return e.replace("(s32) ", "").replace("(u32) ", "") if "(" in e else "(s32) " + e


def program(rng, n=None):
    return "\n".join(stmt(rng) for _ in range(n or rng.randint(2, 8)))


def pair(rng):
    pre = [stmt(rng) for _ in range(rng.randint(2, 4))]
    post = [stmt(rng) for _ in range(rng.randint(2, 4))]
    if rng.random() < .75:  # the edits that make recipes: casts and operand order around plain variables
        x, y, z = rng.sample(VARS, 3)
        op = rng.choice(OPS)
        e, after = rng.choice([
            (f"{x} {op} {y}", f"({rng.choice(TYPES)}) {x} {op} {y}"), (f"({rng.choice(TYPES)}) {x} {op} {y}", f"{x} {op} {y}"),
            (f"{x} {op} {y}", f"{y} {op} {x}"), (f"{x} {op} {y} {op} {z}", f"({x} {op} {y}) {op} {z}"),
            (f"{x} >> 24", f"(s8) {x}"), (f"{x} {op} {y}", f"{x} {rng.choice(OPS)} {y}"), (f"*{x}", f"~{x}"),
            (f"{x}", f"({rng.choice(TYPES)}) {x}"), (f"{x} {op} 1", f"{x} {op} {y}")])
    else:
        e = expr(rng)
        after = mutate(rng, e)
    shape = rng.choice(STMTS)
    v = rng.choice(VARS)
    mid_a, mid_b = shape.format(v=v, e=e), shape.format(v=v, e=after)
    if rng.random() < .1:
        mid_b = stmt(rng, mutate(rng, expr(rng)))
    extra = rng.choice(["", "", "", "", "", "", "", "", "#define X 1\n", "__asm__(\"nop\");\n", "asm_x = 1;\n"])
    return ["\n".join(pre + [mid_a] + post) + "\n" + extra, "\n".join(pre + [mid_b] + post) + "\n" + extra]


def template(rng):
    if rng.random() < .1:
        return [program(rng, 3), program(rng, 3)]
    return pair(rng)


def recipe(rng):
    for _ in range(40):
        b, a = pair(rng)
        r = ER.template(b, a)
        if r:
            src = rng.choice([b, a, program(rng), b + "\n" + b, b.replace("temp_v0", "q1").replace("arg0", "q2")])
            if rng.random() < .1:
                r = dict(r, start=rng.choice([0, 1, 99, r["start"] + 1]), length=rng.choice([0, 1, 3, 20]))
            return [src, r]
    return [program(rng), {"pattern": ["$0", "+", "1"], "replacement": ["$0", "-", "1"], "start": 0, "length": 3}]


FUNCTIONS = {"expression_recipes.template": template, "expression_recipes.apply": recipe}
