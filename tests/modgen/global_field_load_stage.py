"""Generators for global_field_load_stage (tests/module_diff.py): a run of plain local assignments, then `slot = M2C_FIELD(G, T *, K) + rest;`."""
from . import wave90a_shapes as w

STORES = ["buf[0] = 1.0f;", "buf[1] = 2.5f;", "x = 3;", "y = x + 1;", "z = 0;", "buf[2] = arg0 * 2;", "n = f(x);", "*(s32 *) p = 1;",
          "{gb} = 5;", "m = {gb} + 1;", "q = *p;", "*r = 2;", "M2C_FIELD(g2, s32 *, 4) = 1;"]
RHS = ['{f} + (n << 6)', '{f}', "{f} + (n << 6)", "{f}", "{f} + g(1)", "1 + {f}", "{f} * 2", "({f}) + 1", "{f} + {f}"]


def args(rng):
    name = w.pick_name(rng)
    gb = rng.choice(w.BASES)
    field = f"M2C_FIELD({gb}, {rng.choice(['s32 *', 'u8 *', 'f32 *'])}, {rng.choice(w.OFFSETS)})"
    if rng.random() < .05:
        field = field.replace(", ", ",  ", 1)
    lhs = rng.choice(["slot", "ptr", "val"])
    clean = STORES[:6]
    stmts = [rng.choice(clean if rng.random() < .85 else STORES).format(gb=gb) for _ in range(rng.choice((1, 2, 3, 3, 4, 5)))]
    stmts.append(f"{lhs} = " + rng.choice(RHS).format(f=field) + ";")
    if rng.random() < .6:
        stmts.append("y = slot;")
    if rng.random() < .2:
        stmts = ["{"] + ["    " + s for s in stmts] + ["}"]
        stmts = ["if (x != 0)"] + stmts if rng.random() < .8 else stmts
    if rng.random() < .3:
        stmts = stmts + ["slot = " + rng.choice(RHS).format(f=field) + ";"]
    decls = ["s32 x;", "s32 y;", "s32 z;", "s32 n;", "s32 m;", f"s32 {lhs};", "f32 buf[4];", "s32 *p;"]
    decls = [d for d in decls if rng.random() < .9]
    if rng.random() < .07:
        decls.append(f"s32 {gb};")
    if rng.random() < .03:
        stmts.insert(0, "s32 __repair_field_base;")
    src = w.func(rng, name, decls, stmts)
    return [src, w.target(rng, name)]


FUNCTIONS = {"global_field_load_stage.variants": args}
