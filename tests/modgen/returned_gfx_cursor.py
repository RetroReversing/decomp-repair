"""Generators for returned_gfx_cursor (tests/module_diff.py): m2c display-list routines `Gfx *f(Gfx *gfx, ...)` in the draft spellings the module
reads (M2C_FIELD stores, record-typed `Rec_` fields, byte-offset casts and `__repair_record_` members, cursor locals t2 = arg0 + 8), with
stray cursor arguments, calls between the words, out-of-order stores and spoilers (a wrong return, a repeated offset, a leading-zero number)."""
import random

VALUES = ["0xDA380001", "temp_a1 + 0x80000000", "0xFE000000", "g(a)", "0x300000", "0xE3000A01", "arg1", "temp_a1", "(s32) temp_a1", "h(arg1) + 4", "0"]


def store(rng, kind, base, off, value, tag):
    if kind == "field":
        return f"M2C_FIELD({base}, s32 *, {off if rng.random() < .8 else hex(off)}) = {value};"
    if kind == "record":
        return f"(((Rec_f_{tag} *) {base})->m{off:X}) = {value};" if rng.random() < .7 else f"((Rec_f_{tag} *) {base})->m{off:X} = {value};"
    if kind == "cast":
        return rng.choice([f"*((int *)((char *){base} + {off})) = {value};", f"(*(s32 *)((char *)({base}) + {off})) = {value};",
                           f"((__repair_record_{tag}*){base})->field_{off:X} = {value};"])
    return f"M2C_FIELD({base}, s32 *, {off}) = {value};"


def variants(rng):
    kind = rng.choice(["field", "field", "field", "record", "cast"])
    cursor = rng.choice(["arg0", "gfx", "arg2"])
    n = rng.choice([1, 1, 2, 2, 3])
    names = ["t2", "t3", "t4"]
    chained = rng.random() < .3
    pre, body, decls = "", [], []
    if chained:
        decls.append(f"    void *{names[0]};")
        if n > 2:
            decls.append(f"    void *{names[1]};")
    if rng.random() < .6:
        decls.append("    s32 temp_a1;")
    if kind == "cast" and rng.random() < .3:
        decls = [d.replace("    void *", "    register void *") for d in decls]
    bases = [cursor]
    if chained:
        body.append(f"    {names[0]} = {cursor} + 8;")
        bases.append(names[0])
        if n > 2:
            body.append(f"    {names[1]} = {names[0]} + 8;")
            bases.append(names[1])
    stores = []
    for k in range(n):
        v0, v1 = rng.choice(VALUES), rng.choice(VALUES)
        if chained and k < len(bases):
            b = bases[k]
            offs = (0, 4)
        elif chained:
            b, offs = names[0], (8 * (k - 1), 8 * (k - 1) + 4)
        else:
            b, offs = cursor, (8 * k, 8 * k + 4)
        if rng.random() < .15:
            offs = (offs[0], offs[1] + rng.choice([0, 4]))
        one = [store(rng, kind, b, offs[0], v0, cursor), store(rng, kind, b, offs[1], v1, cursor)]
        if rng.random() < .3:
            one.insert(1, rng.choice(["temp_a1 = foo(arg1);", "temp_a1 = arg1 + 1;", "temp_a1 = 3;", f"temp_a1 = {cursor};", "bar(arg1);", "x = arg1;"]))
        stores.append(one)
    if chained and rng.random() < .5:
        stores.reverse()
    for one in stores:
        body += ["    " + s for s in one]
        if rng.random() < .3:
            body.append(rng.choice([f"    g(a, temp_a1, b, {cursor});", f"    g(a, {cursor});", f"    q(1, 2, {cursor});"]))
    last = rng.choice([cursor, cursor, names[0] if chained else cursor, names[1] if chained and n > 2 else cursor])
    total = 8 * n if rng.random() < .93 else 8 * n + 8
    body.append(f"    return {last} + {total if last == cursor or True else total};")
    if rng.random() < .1:
        body.append(rng.choice(["    if (x) { return arg1; }", "    return 8;"]))
    if rng.random() < .05:
        body.insert(rng.randint(0, len(body)), "    M2C_FIELD(arg1, s32 *, 010) = 1;")
    header = rng.choice([f"void *func_80001234(void *{cursor}, s32 arg1) {{", f"u8 *func_80001234(u8 *{cursor}, s32 arg1, s32 a, s32 b) {{",
                         f"char *func_80001234(s32 arg1, char *{cursor}) {{", f"Gfx *func_80001234(Gfx *{cursor}) {{"])
    top = ""
    if rng.random() < .7:
        top += rng.choice(["void g(s32, s32, s32, void *);\n", "s32 g(s32 a, s32 b);\n", "void g(s32);\n", "s32 g(s32, void *);\n", ""])
    if kind == "record":
        top = ("typedef struct {\n    s32 m0;\n    s32 m4;\n    char pad8[0x8];\n    s32 m10;\n} Rec_f_" + cursor + ";\n") + top
        if rng.random() < .15:
            top = top.replace("char pad8[0x8];", "u8 pad8[8];")
    if kind == "cast":
        top = f"typedef struct {{\n    s32 field_0;\n    s32 field_4;\n    s32 field_8;\n    s32 field_C;\n}} __repair_record_{cursor};\n" + top
    if rng.random() < .15:
        top += "typedef struct { unsigned int w0; unsigned int w1; } RepairGfxWords;\n"
    if rng.random() < .1:
        header = "INCLUDE_ASM(\"asm/nonmatchings/x\", func_80001234);"
        return [top + header + "\n", "func_80001234"]
    src = top + header + "\n" + "\n".join(decls + body) + "\n}\n"
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"returned_gfx_cursor.variants": variants}
