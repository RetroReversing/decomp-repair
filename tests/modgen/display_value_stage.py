"""Generators for display_value_stage (tests/module_diff.py): `g = cursor; *(g) = <heavy value>;` runs on a global display cursor."""

VALUES = ["(*(u32 *) arg0 * *(u32 *) arg1) >> 8", "a << 8 | b", "x * y", "arg0 + 1", "0xE7000000", "(*(u32 *) &tbl) & 0xFF", "a & 0xFF", "p * q + 3"]


def raw(p, off, v):
    return f"*((s32 *) (((char *) {p}) + {off})) = {v};"


def args(rng):
    kind = rng.choice(["void *", "void * volatile", "s32 *", "u32 * volatile", "CursorRecord *", "float *"])
    typedef = rng.choice(["", "", "typedef struct { s32 value; } Rec;\n", "typedef struct { u8 pad[4]; s32 value; } Rec;\n", "typedef struct { u8 pad[010]; s32 value; } Rec;\n"] * 5)
    cursor = "sCursor"
    lines = []
    for _ in range(rng.randint(1, 3)):
        if rng.random() < .4:
            lines.append(rng.choice(["x = 1;", "y = x + 1;", "g();", "if (x) {", "}", "return;"]))
        lines.append(f"g = {cursor};")
        for k in range(rng.randint(1, 3)):
            style = rng.random()
            v = rng.choice(VALUES)
            if rng.random() < .1:
                v = "(*(u32 *) a)"
            if style < .35:
                lines.append(raw("g", 4 * k, v))
            elif style < .6:
                lines.append(f"((CursorRecord *) g)[{rng.choice(['0', '1', '0x1'])}].w{rng.choice('01')} = {v};")
            elif style < .75 and typedef:
                lines.append(f"((Rec *) g)->value = {v};")
            elif style < .85:
                lines.append(f"{rng.choice(['x', 'h'])} = {v};")
            else:
                lines.append(rng.choice(["h();", "{", "stage = 1;"]))
        if rng.random() < .8:
            lines.append(f"{cursor} = g + 2;")
    body = "\n".join("    " + l for l in lines)
    asm = "    asm(\"nop\");\n" if rng.random() < .04 else ""
    pre = rng.choice(["", "", "", "#define X 1\n"])
    src = f"{pre}{typedef}extern {kind} {cursor};\nvoid f(void *arg0, void *arg1)\n{{\n    void *g;\n    s32 x;\n    s32 y;\n{asm}{body}\n}}\n"
    return [src, rng.choice(["f"] * 20 + ["g"]), rng.choice(["", "", "int x;", "typedef int CursorRecord;"])]


FUNCTIONS = {"display_value_stage.variants": args}
