"""Generators for decoded_byte_repairs: `x = (y = z >> N);` chains after an unsigned byte load, with address escapes and decoys."""
from decomprepair import decoded_byte_repairs as _m


def args(rng):
    ty = rng.choice(["unsigned int"] * 8 + ["u32"] * 4 + ["int", "u16", "unsigned short", "u8", "s8", "signed char", "unsigned char"])
    x, y, z = rng.sample(["a", "b", "c", "d", "val"], 3)
    shift = rng.choice(["3", "1", "7", "8", "0", "2u", "0x2", "010", "5"] + ["3"] * 12)
    load = rng.choice([f"{z} = *((u8 *)p);"] * 20 + [f"{z} = *((unsigned char *) p);", f"{z} = *((u8 *)(p + 1));", f"{z} = *((u8 *)p, q);", f"{z} = *(u8 *)p;", f"{z} = *((s8 *)p);", f"{z} = *((u8 *)p) + 1;", f"{z} = *((u8 *) 4);", f"{z}=*( ( u8 * ) p );"])
    gap = rng.choice(["", "g();"] * 6 + ["g();", f"{z}++;", f"{z} = 3;", f"if (k) {{ g(); }}", f"{x} = 1;", f"q = &{z};", f"q = &{x};", "label: g();", f"h(&{z});"])
    chain = rng.choice([f"{x} = ({y} = {z} >> {shift});"] * 8 + [f"{x}=({y}={z}>>{shift});", f"{x} = ({y} = {y} >> {shift});", f"{x} = ({x} = {z} >> {shift});"])
    decl_style = rng.random()
    if decl_style < .7:
        decls = f"    {ty} {x};\n    {ty} {y};\n    {ty} {z};\n"
    elif decl_style < .85:
        decls = f"    {ty} {x}, {y}, {z};\n"
    else:
        decls = f"    {ty} {x};\n    {ty} {y};\n    if (k) {{ {ty} {z}; }}\n"
    extra = rng.choice([""] * 12 + [f"    {ty} {z};\n", "    int k2;\n"])
    after = rng.choice(["", "    use(a, b, c);\n", f"    use(&{x});\n" if rng.random() < .3 else "    g();\n"])
    more = rng.choice([chain, chain + "\n    " + chain.replace(x, "e", 1)]) if rng.random() < .1 else chain
    src = f"void f(u8 *p, int k) {{\n{decls}{extra}    {load}\n    {gap}\n    {more}\n{after}}}\n"
    if rng.random() < .06:
        src = src.replace("void f(", "void f2(void) { g(); }\nvoid f(")
    if rng.random() < .04:
        src = src.replace("    g();", "    throw 1;").replace("{\n", "{\n    auto l = [&](){ };\n", 1)
    if rng.random() < .9:
        src = "typedef unsigned char u8;\ntypedef signed char s8;\ntypedef unsigned short u16;\ntypedef unsigned int u32;\n" + src
    header = rng.choice(["", "", "", "typedef unsigned char u8;\n", "#define val 1\n"])
    arch = rng.choice(["mips"] * 30 + ["x86", "arm", None, "foo"])
    language = rng.choice(["c"] * 30 + ["cpp", None])
    bits = rng.choice([32] * 30 + [16, None])
    return [src, "f" if rng.random() < .96 else "g", header, arch, language, bits]


FUNCTIONS = {"decoded_byte_repairs.variants": args}
WRAPPERS = {"decoded_byte_repairs.variants": lambda s, n, h, arch, language, bits: _m.variants(s, n, h, arch, language=language, int_bits=bits)}
