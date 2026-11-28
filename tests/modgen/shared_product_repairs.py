"""Generators for shared_product_repairs: `(x * sine)` products each used twice (`bc - (x * sine)`, `bc + (x * sine)`) in a matrix-builder body."""
from .wave3_m_common import func

KINDS = ["float", "f32", "double", "int", "unsigned int", "u32"]


def variants(rng):
    ty = rng.choice(KINDS)
    ty2 = ty if rng.random() < .9 else rng.choice(KINDS)
    pairs = [("x", "sine"), ("y", "sine"), ("z", "sine")][:rng.randint(1, 3)]
    uses = []
    for a, b in pairs:
        for op in ("-", "+") if rng.random() < .9 else ("-",):
            uses.append(f"out[{len(uses)}] = bc {op} ({a} * {b});")
    pre = rng.choice(["", "foo();\n    ", "t = 1;\n    bar(x);\n    "])
    mid = rng.choice(["", "baz();\n    ", "sine = 2;\n    ", "{ q = 1; }\n    ", "x++;\n    "])
    decl = f"    {ty} x, y, z;\n    {ty2} sine;\n    {ty} bc;\n" if rng.random() < .8 else f"    {ty} bc;\n"
    sig = rng.choice([f"({ty} x, {ty} y, {ty2} z, {ty} sine)", "(void)", f"({ty} x, {ty} y)"])
    body = decl + "    " + pre + mid + ("\n    ".join(uses))
    if rng.random() < .05:
        body += "\n    __repair_x_sine = 1;"
    src = func(rng, body).replace("(void)", sig, 1)
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"shared_product_repairs.variants": variants}
