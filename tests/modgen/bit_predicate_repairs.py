"""Generators for bit_predicate_repairs: `(word & mask) == mask` sites on scalar locals, staged assignments, and existing helpers."""
from decomprepair import bit_predicate_repairs as _m


def mask_expr(rng, names):
    m = rng.choice(names)
    r = rng.random()
    if r < .55:
        return m
    if r < .8:
        return f"(1 << {rng.choice(names)})"
    if r < .93:
        return f"(u32){m}"
    return f"(unsigned int)  {m}"


def args(rng):
    ty = rng.choice(["int", "unsigned int", "u32", "s32", "short", "u8", "s16", "unsigned char"] + ["int", "u32"] * 3)
    names = ["a", "b", "m", "n"]
    decls = []
    if rng.random() < .5:
        decls.append(f"    {ty} {', '.join(names[:3])};")
    else:
        decls.extend(f"    {ty} {x};" for x in names[:3])
    if rng.random() < .6:
        decls.append(f"    {rng.choice(['int', 'u32', 'unsigned int'])} r, t;")
    else:
        decls.append("    int r;")
    stmts = []
    for _ in range(rng.randint(1, 3)):
        w, m = rng.choice(names[:3]), mask_expr(rng, names[:3])
        pred = f"({w} & {m}) == {m}" if rng.random() < .85 else f"({w}&{m})=={m}"
        form = rng.random()
        if form < .45:
            stmts.append(f"    r = {pred};")
        elif form < .6:
            stmts.append(f"    {rng.choice(['int', 'u32'])} q = {pred};")
        elif form < .75:
            stmts.append(f"    if ({pred}) {{ g(); }}")
        elif form < .85:
            stmts.append(f"    r = {pred};\n    t = {rng.choice(['a', 'b', 'r'])} + {rng.choice(['m', 'b', '3'])};")
        else:
            stmts.append(f"    r = ({w} & {m}) == {rng.choice(names)};")
        if rng.random() < .2:
            stmts.append("    g();")
    src = "typedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\ntypedef unsigned char u8;\n" * (rng.random() < .93) + f"int f(void) {{\n" + "\n".join(decls) + "\n" + "\n".join(stmts) + "\n    return r;\n}\n"
    x = rng.random()
    if x < .12:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif x < .2:
        src = src.replace("int f(void)", "int f(int *a)")
    elif x < .25:
        src = src.replace("g();", "r = &m;", 1)
    elif x < .3:
        src = src.replace("    r = ", "    t = &a; r = ", 1)
    elif x < .36:
        src = src.replace("int f(", "long long z;\nint f(")
    elif x < .4:
        src = src.replace("    return r;", "    {int a;}\n    return r;", 1)
    if rng.random() < .15:
        k = rng.randint(0, 6)
        depth = lambda t: "do{" * k + t + "}while(0);" * k
        helper = f"static __inline__ int __repair_bit_predicate(unsigned int word,unsigned int mask){{{depth('return (word&mask)==mask;')}}}\n"
        if rng.random() < .3:
            helper = helper.replace("(word&mask)==mask", "(word&mask)==word")
        src = helper + src.replace("r = (a & m) == m;", "r = __repair_bit_predicate(a,m);").replace("g();", "r = __repair_bit_predicate(a, m);", 1)
    header = rng.choice(["", "", "", "typedef unsigned int u32;\n", "#define m 1\n", "typedef int s32;\ntypedef unsigned char u8;\n"])
    arch = rng.choice(["mips"] * 20 + ["x86", "ppc", None, "foo"])
    language = rng.choice(["c"] * 40 + ["cpp", None])
    bits = rng.choice([32] * 40 + [16, None])
    return [src, "f" if rng.random() < .97 else "g", header, arch, language, bits]


FUNCTIONS = {"bit_predicate_repairs.variants": args, "bit_predicate_repairs.stages": args}
WRAPPERS = {
    "bit_predicate_repairs.variants": lambda s, n, h, arch, language, bits: _m.variants(s, n, h, arch, language=language, int_bits=bits),
    "bit_predicate_repairs.stages": lambda s, n, h, arch, language, bits: _m.stages(s, n, h, arch, language=language, int_bits=bits),
}
