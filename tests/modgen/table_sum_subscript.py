"""Generators for table_sum_subscript: m2c byte-table reads through `i + T` (pointer form and `M2C_FIELD((i + T), u8 *, K)`),
with extern declarations of the table, casts, other uses of the table, and spoilers."""
from . import common

TYPES = ["char", "s8", "u8", "u8", "s16"]
INDEX = ["i", "(i * 2)", "arg0", "(i + 1)", "()", "i + 1", "(a)(b)"]


def read(rng, t):
    idx = rng.choice(INDEX[:4] if rng.random() < .8 else INDEX)
    ty = rng.choice(["u8", "u8", "s8", "u16"])
    k = rng.random()
    if k < .35:
        total = f"{idx} + {t}" if rng.random() < .6 else f"{t} + {idx}"
        off = rng.choice(["1", "0x2", "0", "0X10", "00", "010", "3"])
        body = f"M2C_FIELD(({total}), {ty} *, {off})"
    elif k < .45:
        body = f"M2C_FIELD ( ( {idx} + {t} ) , {ty} * , 4 )"
    else:
        total = f"{idx} + {t}" if rng.random() < .6 else f"{t} + {idx}"
        body = f"*({ty} *)({total})"
    cast = rng.choice(["", "", "", "(u8)", "(s8) ", f"({ty})"])
    return cast + body


def args(rng):
    tables = rng.sample(["T", "U", "tab"], rng.randint(1, 3))
    decls = [f"{rng.choice(['', ' ', '\t'])}extern {rng.choice(TYPES[:4] if rng.random() < .9 else TYPES)}{rng.choice([' ', '  '])}{t}[{rng.choice(['', ' '])}];" for t in tables]
    stmts = []
    for _ in range(rng.randint(1, 5)):
        t = rng.choice(tables)
        k = rng.random()
        if k < .7:
            stmts.append(f"    {rng.choice(['a', 'b'])} = {read(rng, t)};")
        elif k < .75:
            stmts.append(f"    p = &{read(rng, t)};")
        elif k < .8:
            stmts.append(f"    q = {read(rng, t)}[2];")
        elif k < .85:
            stmts.append(f"    r = *{t};")
        elif k < .9:
            stmts.append(f"    s = {t}[1];")
        elif k < .95:
            stmts.append(f"    x = {read(rng, t)} && y;")
        else:
            stmts.append("    " + common.c_text(rng, 3))
    name = rng.choice(["func", "func", "func", "other"])
    src = "\n".join(decls) + "\nvoid func(s32 arg0) {\n    s32 i;\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("+", "-")
    return [src, name]


FUNCTIONS = {"table_sum_subscript.variants": args}
