"""Generators for nested_byte_base_swap (tests/module_diff.py)."""

NAMES = ["step", "func_8000B000", "run"]


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    base = rng.choice(["base", "ptr", "tbl"])
    sym = rng.choice(["gTable", "D_80010000", "base"])
    ext = rng.choice([f"extern char {sym}[];", f"extern char {sym}[];", f"extern int {sym}[];"])
    td = rng.choice(["typedef unsigned char u8;\ntypedef signed char s8;\n",
                     "typedef signed char s8;\n",
                     "typedef unsigned char u8;\n#define u8 x\n"])
    decl = rng.choice([f"    u8 *{base};", f"    {{ u8 *{base}; }}", f"    u8 *{base}, other;"])
    inner_lbl = "    inner:\n" if rng.random() < 0.12 else ""
    extra_jmp = "    goto loop;\n" if rng.random() < 0.12 else ""
    addr = rng.choice(["", f"    take(&{base});\n", f"    take(&({base}));\n", f"    take(&&loop);\n"])
    write2 = f"    {base}++;\n" if rng.random() < 0.12 else ""
    body = (
        f"{decl}\n    s32 acc;\n    s32 i = n;\n"
        f"    {base} = {sym};\n"
        f"loop: {{\n{inner_lbl}"
        f"        acc = row + (col + {sym}) + *(s8 *)({base} + idx);\n"
        f"    }}\n    if (i--) goto loop;\n"
        f"{extra_jmp}{addr}{write2}"
    )
    if rng.random() < 0.08:
        body = "    #ifdef FOO\n" + body + "    #endif\n"
    if rng.random() < 0.08:
        body = "    class C {};\n" + body
    src = f"{ext}\n{td}s32 {fn}(s32 row, s32 col, s32 idx, s32 n) {{\n{body}    return acc;\n}}\n"
    r = rng.random()
    if r < 0.2:
        return [src, name]
    hdr = rng.choice(["", "#include \"h.h\"\n", "#define X 1\n", "/* ok */"])
    if r < 0.28:
        return [src, name, None]
    if r < 0.45:
        return [src, name, hdr]
    fl = rng.choice([None, [], ["-O2"], ["-DFOO=1"], ["-include", "a.h"], ["@rsp"]])
    return [src, name, hdr, fl]


FUNCTIONS = {"nested_byte_base_swap.variants": args}
