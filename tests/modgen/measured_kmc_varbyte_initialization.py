"""Generators for measured_kmc_varbyte_initialization (tests/module_diff.py): the variable-byte draft and its rows, varied."""
from . import common

SOURCE = """s32 {sig}({params}) {{
    s32 {first};
    s32 {byte};
    s32 {acc};
    s32 {unused};
    {first} = {call}({fa}) & 0xFF;
    {unused} = {first};
    if ({first} & 0x80) {{
        {acc} = {first} & 0x7F;
        do {{
            {byte} = {call}({a}) & 0xFF;
            {acc} = ({acc} << 7) + ({byte} & 0x7F);
        }} while ({byte} & 0x80);
        {unused} = {acc};
    }}
    return {acc};
}}"""


def variants(rng):
    ns = rng.sample(["first", "byte", "acc", "unused", "t"], 4)
    if rng.random() < .05:
        ns[3] = ns[0]
    args = rng.choice(["", "x", "x, y", "x,y"])
    fa = rng.choice([args, args, "", "x"])
    fmt = dict(sig=rng.choice(["f", "f", "g"]), params=rng.choice(["s32 x, s32 y", "void"]), first=ns[0], byte=ns[1], acc=ns[2], unused=ns[3],
               call=rng.choice(["read", "read", "get"]), fa=fa, a=args)
    src = SOURCE.format(**fmt)
    if rng.random() < .1:
        src = src.replace(rng.choice(["s32 " + ns[2], "return"]), rng.choice(["volatile s32 " + ns[2], "goto x; return"]), 1)
    if rng.random() < .1:
        src = src.replace(f"{ns[3]} = {ns[2]};", f"use({ns[3]});")
    if rng.random() < .05:
        src = src.replace("0x80", "0x81", 1)
    if rng.random() < .08:
        src = src.replace("s32 f", "u32 f").replace("s32 g", "u32 g")
    if rng.random() < .1:
        src += "\n" + common.c_text(rng, 4)
    h = rng.choice(["0xff", "255", "0xFF", "0Xff"])
    a1 = ("|", f"andi $s0, $v0, {h}", "move $v1, $v0")
    a2 = ("<", f"andi $v0, $v0, {h}", "")
    rows = [a1, a2]
    if rng.random() < .08:
        rows = rows[:1]
    if rng.random() < .05:
        rows[0] = ("|", "andi $s0, $v0, 0xfe", "move $v1, $v0")
    if rng.random() < .3:
        rows.insert(rng.randrange(len(rows) + 1), (" ", "nop", "nop"))
    if rng.random() < .1:
        rows[rng.randrange(len(rows))] = (" ",) + rows[0][1:]
    header = rng.choice([""] * 6 + [f"#define {rng.choice(ns + [fmt['call']])} other", "extern s32 q;"])
    return [src, rng.choice([fmt["sig"]] * 9 + ["nope"]), header, rows]


FUNCTIONS = {"measured_kmc_varbyte_initialization.variants": variants}
