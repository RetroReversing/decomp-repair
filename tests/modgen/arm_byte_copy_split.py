"""Generators for arm_byte_copy_split (tests/module_diff.py): a byte read once into a wide local and read in both arms of an if/else."""


def args(rng):
    w = rng.choice(["temp_a0", "w", "v0"])
    wt = rng.choice(["s32", "u32", "int", "unsigned int", "u8", "s16", "unsigned", "long", "float"] if rng.random() < .1 else ["s32", "u32", "int", "u8", "u16"])
    cast = rng.choice(["*(u8 *) (rec + 4)", "*((u8 *) (rec + 4))", "*(s16 *)(rec + 6)", "*(unsigned char *) rec", "*(s8 *) (rec + 1)", "rec[2]"])
    decls = [f"    {wt} {w};", "    s32 x;", "    s32 kind;"]
    if rng.random() < .1:
        decls.append(f"    s32 {w};")
    if rng.random() < .1:
        decls.append(f"    s32 {w}_byte;")
    assign = f"    {w} = {cast};"
    if rng.random() < .15:
        assign += f"\n    {w} = {rng.choice([cast, '3', 'foo()'])};"
    mid = rng.choice(["", "", "    kind = foo();\n", f"    n = {w};\n", "    if (z) {\n    }\n", "    {\n", "    lbl:\n", "    goto out;\n"])
    arm1 = rng.choice([f"x = table[{w} + 8];", f"x = {w};", "x = 1;", f"{w}++;", f"{w} = 2;", f"x = ({w} << 2);", f"p = &{w};"])
    arm2 = rng.choice([f"x = table[{w} + 0x8C];", f"x = {w} + 1;", "x = 2;", f"{w} += 1;"])
    cond = "if (kind != 9)"
    if rng.random() < .1:
        cond = "if (kind) x = 0; " + cond
    ifs = f"    {cond} {{\n        {arm1}\n    }} else {{\n        {arm2}\n    }}\n"
    if rng.random() < .1:
        ifs = ifs.replace("} else {", "} else\n    x = 3; {", 1) if False else ifs.replace("} else {", "}\n    else {")
    if rng.random() < .1:
        ifs += rng.choice(["    asm(\"nop\");\n", "#define X 1\n", "    return;\n"])
    tail = "    return;\n" if rng.random() < .2 else ""
    src = "void f(u8 *rec) {\n" + "\n".join(decls) + "\n" + assign + "\n" + mid + ifs + tail + "}\n"
    if rng.random() < .1:
        src = src.replace("\n" + assign + "\n", f"\n    if (c) {{\n    {assign}\n    }}\n", 1)
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"arm_byte_copy_split.variants": args}
