"""Generators for table_slot_self_stage (tests/module_diff.py): `V = TABLE[E];`, `V = TABLE[E] + K;`, `V = &TABLE[E][K];` on local pointers."""
from . import common

TYPES = ["MVtx16", "Tri", "u8", "const Vtx", "Obj"]
INDEXES = ["o->model", "m", "a + 1", "i * 2", "f(x)", "k = 2", "v", "n++", "idx[3]"]
TAILS = ["", "", "", " + 4", " - 1", " + v", " + (a ? 1 : 2)", " + f(1)", " + a[2]", " * 2"]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    vs = rng.sample(["verts", "tri", "v", "p"], rng.randint(1, 3))
    out = ["void f(s32 m) {"]
    for v in vs:
        if rng.random() < .92:
            out.append(f"{ind}{rng.choice(TYPES)} *{v};")
    if rng.random() < .1:
        out.append(f"{ind}volatile int z;")
    for _ in range(rng.randint(1, 4)):
        v = rng.choice(vs)
        sym = rng.choice(["TABLE", "T", "tab", v, rng.choice(vs)])
        idx = rng.choice(INDEXES)
        r = rng.random()
        if r < .35:
            st = f"{v} = {sym}[{idx}];"
        elif r < .6:
            st = f"{v} = {sym}[{idx}]{rng.choice(TAILS)};"
        elif r < .9:
            st = f"{v} = &{sym}[{idx}][{rng.choice(['k', '0', 'q * 2', v, 'g(1)', 'k = 3'])}];"
        else:
            st = f"{v} = {sym}[{idx}] ;"
        out.append(ind + st)
        if rng.random() < .6:
            out.append(ind + rng.choice(["x = y;", f"{vs[0]} = 0;", "z = a * 2;", "foo(1);", "w = (u + 2);", f"w = {v}->a;", "n = {1};"]))
    if rng.random() < .15:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


def stages(rng):
    return variants(rng)


FUNCTIONS = {"table_slot_self_stage.variants": variants, "table_slot_self_stage.stages": stages}
