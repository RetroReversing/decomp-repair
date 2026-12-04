"""Generators for volatile_local_drop_repairs (tests/module_diff.py): functions whose leading declarations include `volatile` locals."""
from . import wave90a_shapes as w

KINDS = ["s32", "u8", "f32", "volatile s32", "int", "s32 *", "u16"]


def args(rng):
    name = w.pick_name(rng)
    decls = []
    for _ in range(rng.randint(0, 5)):
        kind = rng.choice(["volatile s32", "volatile u8", "volatile f32", "s32", "u8", "volatile  s32", "\tvolatile s32"] + KINDS)
        decls.append(f"{kind} {rng.choice(w.LOCALS)};")
    stmts = w.sprinkle(rng, ["x = 1;", "volatile s32 late;" if rng.random() < .3 else "n = 2;", "if (a != 0)", "{", "    t = a;", "}"])
    if rng.random() < .5:
        stmts = [s for s in stmts]
    src = w.func(rng, name, decls, stmts)
    if rng.random() < .05:
        src = src.replace("{", "{ #pragma x", 1)
    if rng.random() < .03:
        src = "class C {};\n" + src
    if rng.random() < .05:
        src = src.replace(name + "(", name + " (", 1)
    return [src, w.target(rng, name)]


FUNCTIONS = {"volatile_local_drop_repairs.variants": args}
