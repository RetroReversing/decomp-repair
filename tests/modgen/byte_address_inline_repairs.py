"""Generators for byte_address_inline_repairs: `*(T *)((u8 *)root + K)` accessor sites on void pointers, with debug flags and branch pairs."""
from decomprepair import byte_address_inline_repairs as _m


def site(rng, root):
    ty = rng.choice(["int", "unsigned int", "short", "s32", "u16", "float", "char", "long"])
    cast = rng.choice(["u8", "unsigned char", "s8", "char", "signed char", "u16", "int", "u8"])
    off = rng.choice(["4", "0x10", "0", "32767", "32768", "-4", "8u", "012", "0x7FFF", "n"])
    form = rng.random()
    if form < .8:
        return f"*({ty} *)(({cast} *){root} + {off})"
    if form < .9:
        return f"*({ty} *)(({cast} *){root}+{off})"
    return f"*({ty} *)( ( {cast} * ) {root} + ({off}) )"


def args(rng):
    root = rng.choice(["p", "base", "q"])
    param = f"void *{root}"
    nsites = rng.randint(1, 5)
    stmts = []
    for i in range(nsites):
        kind = rng.random()
        if kind < .5:
            stmts.append(f"    x{i % 2} = {site(rng, root)};")
        elif kind < .7:
            stmts.append(f"    if (c) {{ y = {site(rng, root)}; }}")
        elif kind < .85:
            stmts.append(f"    use({site(rng, root)}, c);\n    other(c);")
        else:
            stmts.append(f"    f2({site(rng, root)});\n    g(1);")
    if rng.random() < .3:
        stmts.insert(rng.randint(0, len(stmts)), "    if (c) a = b; else a = d;")
    if rng.random() < .15:
        stmts.insert(0, f"    void *{root}2 = {root};")
    decls = "    int x0, x1, y, a, b, d;\n" if rng.random() < .85 else ""
    if rng.random() < .1:
        decls += f"    int {root};\n"
    src = f"void f({param}, int c, int n) {{\n{decls}" + "\n".join(stmts) + "\n}\n"
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif r < .08:
        src = "typedef int T;\n" + src
    elif r < .1:
        src = src.replace("int c", "const int c")
    elif r < .12:
        src += "#define x0 1\n"
    flags = rng.choice([[], ["-g"], ["-g2"], ["-g0"], ["-ggdb0"], ["-O2", "-g"], ["-g", "-g0"], ["-g3", "-O1"], ["-ggdb"], ["-O2"]])
    header = rng.choice(["", "", "", "int g(int);\n", "#define H 1\n"])
    arch = rng.choice(["mips"] * 12 + ["ppc", "x86", None, "z80"])
    return [src, "f" if rng.random() < .96 else "g", flags, header, arch]


def scopes(rng):
    s = args(rng)
    return [s[0], s[1]]


FUNCTIONS = {"byte_address_inline_repairs.variants": args, "byte_address_inline_repairs.branch_scopes": scopes}
