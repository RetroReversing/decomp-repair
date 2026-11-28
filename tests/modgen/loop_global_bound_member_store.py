"""Generators for loop_global_bound_member_store (tests/module_diff.py): the voice-scan shape with variations."""


def args(rng):
    ty = rng.choice(["s32"] * 5 + ["u32", "s16", "u16", "int"])
    op = rng.choice(["|=", "&=", "^=", "+=", "-=", "="] + ["|="] * 3)
    glob = rng.choice(["gCount"] * 6 + ["i", "gFlags", "count"])
    bt = rng.choice(["u32", "u32", "s32", "int", "u8", "unsigned int", "float"])
    body = f"      off = i * 0x1A0;\n      h = *((s32 *) (((char *) (&gHandles)) + off));\n      if (h == (key | i))\n      {{\n        *(({ty} *) (((char *) (&gFlags)) + off)) {op} 8;\n"
    if rng.random() < .3:
        body += f"        *(({ty} *) (((char *) (&gOther)) + off)) {op} 1;\n"
    if rng.random() < .1:
        body += "        refresh();\n"
    if rng.random() < .1:
        body += "        gCount++;\n"
    if rng.random() < .1:
        body += "        z = (s32) (key);\n"
    body += "      }\n"
    if rng.random() < .1:
        body = body.replace("off = i", "volatile int q = i;\n      off = i")
    cdecl = rng.choice(["long", "long", "s32", "int", "signed int", "u32"])
    after = rng.choice(["  i = 0;\n", "  i = 0;\n", "  use(i);\n", "  i == 3;\n", ""])
    bound = "count"
    extra = rng.choice(["", "", "  use(count);\n"])
    cond = rng.choice([f"i < {bound}"] * 9 + ["i <= count"])
    inner = f"    {bt} count = {glob};\n{extra and '    use(count);'+chr(10)}    for (i = 0; {cond}; i++)\n    {{\n{body}    }}\n"
    if rng.random() < .1:
        inner = inner.replace("    for", "    for", 1).replace("\n    {\n      off", "\n    off", 1)
    header = rng.choice(["", "", "", "RepairWordS32;\n"])
    src = f"{header}void f(u32 key)\n{{\n  {cdecl} i;\n  s32 off;\n  s32 h;\n  {{\n{inner}  }}\n{after}}}\n"
    return [src, rng.choice(["f"] * 14 + ["zz"]), ""]


FUNCTIONS = {"loop_global_bound_member_store.variants": args}
