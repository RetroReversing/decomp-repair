"""Generators for sunk_store_pair_order (tests/module_diff.py): runs of field stores with constants, calls between them."""
from . import common


def store(rng, p):
    off = rng.choice(["0x10", "0x14", "0x18", "0x1C", "0x20", "4", "0x24", "010" if rng.random() < .03 else "8"])
    ty = rng.choice(["s32", "u32", "u16", "f32"])
    k = rng.random()
    if k < .35:
        return f"M2C_FIELD({p}, {ty} *, {off}) = {rng.choice(['0', '1', '0x200', '-1', '1.0f', '0.5f', '2U'])};"
    if k < .55:
        return f"M2C_FIELD({p}, {ty} *, {off}) = {rng.choice(['a', 'b + 1', 'x', 'a * 2'])};"
    if k < .65:
        return f"M2C_FIELD({p}, {ty} *, {off}) = M2C_FIELD({p}, {ty} *, {rng.choice(['0x10', '0x14', '0x18'])}) + 1;"
    if k < .75:
        return f"{p}->{rng.choice(['pos', 'vel', 'size', 'life'])} = {rng.choice(['0', 'a', '3'])};"
    if k < .8:
        return f"*(({ty} *) (((char *) {p}) + {off})) = {rng.choice(['0', 'x'])};"
    return rng.choice(["x = 1;", "y = a;", f"{p}->life = {p}->size;"])


def call(rng, p):
    return rng.choice(["f();", "g(a);", f"h({p});", f"x = k({p}, a);", f"if (a) {{ g(b); }}", "y = m(b) + 1;", f"{p}->pos = n();", "x++;"])


def args(rng):
    p = rng.choice(["p", "rec"])
    stmts = []
    for _ in range(rng.randint(3, 9)):
        stmts.append(call(rng, p) if rng.random() < .22 else store(rng, p))
    body = "\n".join("    " + s for s in stmts)
    extra = rng.choice(["", "", "    volatile int v;\n"]) if rng.random() < .1 else ""
    src = f"void f(void *{p}, s32 a, s32 b) {{\n    s32 x;\n    s32 y;\n{extra}{body}\n}}\n"
    if rng.random() < .05:
        src = src.replace("    s32 y;", "    s32 y;\nlbl:", 1).replace("    x = 1;", "    goto lbl;")
    return [src, rng.choice(["f"] * 24 + ["other"])]


FUNCTIONS = {"sunk_store_pair_order.variants": args}
