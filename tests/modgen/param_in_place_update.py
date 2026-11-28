"""Generators for param_in_place_update (tests/module_diff.py): `temp_fp = arg3 & expr;` over a parameter."""
from . import common

TYPES = ["s32", "u32", "u8", "unsigned int", "unsigned  short", "s16", "int", "char", "float"]


def variants(rng):
    ty = rng.choice(TYPES)
    ty2 = ty if rng.random() < .85 else rng.choice(TYPES)
    params = [f"{ty} arg0", f"{rng.choice(TYPES)} arg1", f"{ty} arg3"] if rng.random() < .9 else ["void"]
    sig = ", ".join(params)
    decls = [f"    {ty2} temp_fp;"] if rng.random() < .9 else []
    if rng.random() < .3:
        decls.append(f"    {rng.choice(TYPES)} temp_a1;")
    op = rng.choice(["&", "|", "^", "<<", ">>", "+", "-", "&", "+"])
    expr = rng.choice(["(-(D_800CA338 == 0))", "0xFF", "3", "arg1", "temp_fp", "0x10u", "08", "x + 1", "(g)"])
    pstr = rng.choice(["arg3", "arg3", "arg0", "arg9"])
    stmt = f"    temp_fp = {rng.choice(['', '(']) if False else ''}{pstr} {op} {expr};"
    if rng.random() < .1:
        stmt = f"    temp_fp = ({pstr} {op} {expr});"
    body = list(decls)
    if rng.random() < .15:
        body.append("    temp_fp = 0;")
    if rng.random() < .3:
        body.append(rng.choice(["    while (n) {", "    do {", "    for (i = 0; i < 3; i++) {", "    if (c) {", "    {"]))
    body.append(stmt)
    for _ in range(rng.randint(0, 3)):
        body.append("    " + rng.choice(["if (temp_fp != 0) {", "use(temp_fp);", "x = temp_fp + 1;", "}", "y = arg3;", "z = arg0;", "temp_fp2 = 1;", ".temp_fp = 2;"]))
    if rng.random() < .3:
        body.append("}")
    src = f"void func_80001000({sig}) {{\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .2:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"])]


FUNCTIONS = {"param_in_place_update.variants": variants}
