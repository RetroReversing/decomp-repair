"""Generators for stored_pair_slide (tests/module_diff.py): `t = E; M = t;` pairs among straight-line statements."""
from .common import mutate

P = '(((char *) arg0) + {})'


def cell(ty, off):
    return f"(*((%s *) {P.format(off)}))" % ty


def args(rng):
    stmts = []
    locals_ = []
    for k in range(rng.randint(2, 5)):
        t = rng.choice(["timer", "phase", "height", "v"])
        if t in locals_:
            continue
        locals_.append(t)
        off = hex(0x30 + 4 * k)
        src = rng.choice([f"{cell('s32', off)} + {rng.randint(1, 9)}", f"{cell('u16', off)} + {rng.randint(0, 3)}",
                          f"arg1 * {rng.randint(2, 5)}"])
        stmts.append(f"{t} = {src};")
        if rng.random() < .85:
            ty = rng.choice(["s32", "s16", "s8"])
            stmts.append(f"*(({ty} *) {P.format(hex(0x60 + 4 * k))}) = {t};")
    for _ in range(rng.randint(0, 4)):
        stmts.insert(rng.randint(0, len(stmts)), rng.choice([
            f"*((s8 *) {P.format('0x71')}) = ~(arg1 >> 0xC);", "other(arg0);", f"x = {cell('s32', '0x10')} + 1;",
            "arg1 = arg1 + 1;", f"*((s32 *) {P.format('0x20')}) = arg1;", "y = arg1;", "z = y;"]))
    if rng.random() < .3:
        stmts.append("if ((height & 0xFFFF) > arg1)\n  {\n    other(arg0);\n  }")
    decls = "".join(f"  s32 {t};\n" for t in locals_) + rng.choice(["  s32 x, y, z;\n", "  s32 x;\n  s32 y;\n  s32 z;\n"])
    inner = "\n  ".join(stmts)
    if rng.random() < .4:
        body = f"{decls}  do {{ {inner}\n  }} while (0);\n"
    else:
        body = f"{decls}  {inner}\n"
    src = f"void func(void *arg0, s32 arg1)\n{{\n{body}}}\n"
    src = mutate(rng, src, [("s32 timer;", "s16 timer;"), ("arg1 = arg1 + 1;", ""), ("do {", "{")], rounds=(0, 0, 0, 1))
    return [src, rng.choice(["func"] * 30 + ["nope"])]


FUNCTIONS = {"stored_pair_slide.variants": args}
