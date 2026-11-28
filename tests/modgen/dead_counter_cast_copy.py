"""Generators for dead_counter_cast_copy (tests/module_diff.py): a slot setter with a counter loop, a cast local and a store."""
from . import common

CASTS = ["u8", "s8", "u16", "s16"]


def cases(rng):
    p = rng.choice(["action", "id_", "p"])
    c = rng.choice(["i", "j", "n"])
    held = rng.choice(["id", "tmp", "t"])
    cast = rng.choice(CASTS)
    expr = rng.choice([f"(({cast}) {p})", f"({cast}) {p}", f"(({cast}){p})"])
    plain = expr[1:-1] if expr.startswith("((") else expr
    ctype = rng.choice(["s16", "u16", "s32", "int", "short"])
    decl = rng.choice([f"    {ctype} {c};", f"    {ctype} {c}, {held};", f"    {ctype} {c};\n    s32 {held};", f"    int a, {c};\n    s32 {held};"])
    if held not in decl:
        decl += f"\n    s32 {held};"
    loop = rng.choice([f"    for ({c} = 1; {c} < 30; {c}++) {{\n        if (o[0x139 + twice({c})] == {expr}) {{\n            return 1;\n        }}\n    }}",
                       f"    {c} = 0;\n    while ({c} < 4) {{ {c}++; }}", f"    for ({c} = 0; {c} < 3; {c}++) {{ x += {c}; }}"])
    assign = rng.choice([f"    {held} = {plain};", f"    {held} = {plain};", f"    {held} = {p};", f"    {held} = {plain};"])
    mid = rng.choice(["", "", f"    {p} = 3;", f"    {held}++;", "    y = 1;", "    if (y) {"])
    use = rng.choice([f"        *((u16 *) ((o + 0x138) + twice({expr}))) = {held} | (((u8) v) << 8);",
                      f"        z = {held} + {expr};", f"        z = twice({expr});", f"        z = {held};", f"        z = {held} + {c};"])
    tail = rng.choice(["", f"    {c} = 0;", "    return 0;"])
    body = "\n".join([decl, loop, assign, mid, "    if (((u32) %s) < 31) {" % held, use, "    }", tail])
    sig = rng.choice([f"s32 slot(u8 *o, u8 {p}, s32 v)", f"s32 slot(u8 *o, {p}, v)", f"void slot(s32 {p}, u8 *o, s32 v)"])
    src = "typedef unsigned char u8;\ninline static int twice(s16 a) { return a * 2; }\n" + sig + "\n{\n" + body + "\n}\n"
    if rng.random() < .1:
        src = src.replace("    if (", "    // c\n    if (", 1)
    if rng.random() < .07:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["slot"] * 19 + ["twice", "zz"])]


FUNCTIONS = {"dead_counter_cast_copy.variants": cases}
