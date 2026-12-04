"""Generators for scope_topology_repairs: shift/add assignments on scalar locals and adjacent do{...}while(0) blocks."""
from decomprepair import scope_topology_repairs as _m


def args(rng):
    ty = rng.choice(["int", "unsigned int", "u32", "s32", "short", "u8"] + ["int", "u32"] * 3)
    names = ["a", "b", "c", "n"]
    decls = [f"    {ty} {', '.join(names)};"] if rng.random() < .5 else [f"    {ty} {x};" for x in names]
    stmts = []
    for _ in range(rng.randint(1, 4)):
        d = rng.choice(names + (["z"] if rng.random() < .08 else []))
        r = rng.random()
        if r < .45:
            rhs = rng.choice(["a << 2", "b * 4", "a + b", "(a << 3) + c", "a << b", "a * b + 1", "n + 4", "a - b", "a & b", "g(a) + b", "a++ + b", "a + 1 + zz"])
            stmts.append(f"    {d} = {rhs};")
        elif r < .8:
            body = rng.choice(["a = b << 1;", "b = a + 1;", "g();", "a = b * 2; c = a + 1;", "if (a) break;", "return a;", "a = (b ? 1 : 2);", "n = a + b;", "a = b << 2;\n        c = a;"])
            stmts.append(f"    do {{\n        {body}\n    }} while (0);")
            if rng.random() < .5:
                stmts.append(rng.choice(["", "    ", "    g();"]).rstrip())
        else:
            stmts.append("    g();")
    src = "typedef unsigned int u32;\ntypedef int s32;\ntypedef unsigned char u8;\n" * (rng.random() < .9) + "int f(int p) {\n" + "\n".join(decls) + "\n" + "\n".join(stmts) + "\n    return a;\n}\n"
    x = rng.random()
    if x < .06:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif x < .1:
        src = src.replace("int f(int p)", "int f(int *a)")
    header = rng.choice(["", "", "", "typedef unsigned int u32;\n", "#define g(x) x\n", "typedef int s32;\ntypedef unsigned char u8;\n"])
    arch = rng.choice(["mips"] * 20 + ["x86", "ppc", None])
    language = rng.choice(["c"] * 40 + ["cpp", None])
    bits = rng.choice([32] * 40 + [16, None])
    return [src, "f" if rng.random() < .97 else "g", header, arch, language, bits]


FUNCTIONS = {"scope_topology_repairs.variants": args}
WRAPPERS = {"scope_topology_repairs.variants": lambda s, n, h, arch, language, bits: _m.variants(s, n, h, arch, language=language, int_bits=bits)}
