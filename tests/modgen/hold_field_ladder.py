"""Generators for hold_field_ladder: hold a nonvolatile record field across if/else-if."""
from . import common

NAMES = ["func_80001234", "state", "tick"]


def source(rng, name):
    in_hdr = rng.random() < 0.45
    vol_struct = rng.random() < 0.1
    vol_typedef = rng.random() < 0.1
    mtype = "my_s32" if vol_typedef else rng.choice(["s32", "u16", "unsigned int", "s8"])
    struct_def = (
        f"{'typedef volatile s32 my_s32;' if vol_typedef else ''}\n"
        f"typedef struct {{ {'volatile ' if vol_struct else ''}{mtype} err; s32 ok; }} Entry;\n"
        f"extern Entry tbl[];\n"
    )
    lines = []
    if not in_hdr:
        lines.append(struct_def)
    if rng.random() < 0.1:
        lines.append(rng.choice([
            "#define tbl 1",
            "#undef err",
            "#define Entry 1",
            "#define __repair_held_err 1",
            "/* __LINE__ */",
            "s32 x = __LINE__;",
            "s32 x = __COUNTER__;",
        ]))
    lines.append(f"void {name}(s32 idx) {{")
    if rng.random() < 0.1:
        lines.append("    Entry *tbl;")
    elif rng.random() < 0.15:
        lines.append("    s32 idx;")
    if rng.random() < 0.08:
        lines.append("    s32 __repair_held_err;")
    n_ladders = rng.randint(1, 10)
    for k in range(n_ladders):
        cmt = "/*c*/" if rng.random() < 0.2 else ""
        val = rng.choice(["0", "3", "0x10", "1U"])
        prefix = "    if (idx) " if rng.random() < 0.1 else "    "
        close_arm = "}" if rng.random() < 0.94 else ""
        lines.append(f"{prefix}if (tbl[{cmt}idx].err == {val}) {{")
        lines.append("        handle();")
        lines.append(f"    {close_arm} else if (tbl[idx].err != 0) {{")
        lines.append("        other();")
        lines.append("    }")
    if rng.random() < 0.15:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    hdr = struct_def if in_hdr else ""
    return "\n".join(lines) + "\n", hdr


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    src, hdr = source(rng, fn)
    a = [src, name]
    r = rng.random()
    if r < 0.65:
        a.append(hdr if hdr else rng.choice(["", "/* empty */", None]))
    return a


FUNCTIONS = {"hold_field_ladder.variants": args}
