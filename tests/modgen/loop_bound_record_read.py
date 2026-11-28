"""Generators for loop_bound_record_read (tests/module_diff.py): `for` loops bounded by a scalar global the source declares extern."""
from . import common

TYPES = ["s32", "u32", "u8", "int", "unsigned  int", "unsigned", "short", "float", "s16", "long"]


def source(rng):
    ind = "    "
    glob = rng.choice(["n", "count", "D_80001000"])
    out = []
    if rng.random() < .95:
        out.append(f"extern {rng.choice(TYPES[:7] * 3 + TYPES)} {glob};" + rng.choice(["", "", " // bound"]))
    out += ["extern s32 rows[4][8];", "", "void f(s32 q) {", ind + "s32 i;", ind + "s32 k;"]
    out.append(f"{ind}rows[0][i] = q;")
    for _ in range(rng.randint(0, 2)):
        out.append(rng.choice([ind + "do { } while (0);", ind + "do {} while(0);", ind + "do { } while (0);  ", ind + "foo();"]))
    for _ in range(rng.randint(1, 3)):
        op = rng.choice(["<", "<", "<=", "!=", ">"])
        out.append(f"{ind}for (k = {rng.choice(['0', '1'])}; k {op} {rng.choice([glob] * 4 + ['m', '5'])}; k++) {{")
        out.append(f"{ind}    rows[k + 1][i] = q;")
        r = rng.random()
        if r < .15:
            out.append(f"{ind}    {glob} = 3;")
        elif r < .25:
            out.append(f"{ind}    {glob}++;")
        elif r < .3:
            out.append(f"{ind}    g(&{glob});")
        elif r < .4:
            out.append(f"{ind}    q += {glob};")
        out.append(ind + "}")
    out.append("}")
    if rng.random() < .1:
        out.append(common.c_text(rng, 5))
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"loop_bound_record_read.variants": variants}
