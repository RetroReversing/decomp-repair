"""Generators for bit_role_repairs: `(w & m) == m` sites (staged by bit_predicate_repairs) among scalar locals with disjoint
lifetimes (reused by scalar_storage_reuse), plus shift/add assignments for the scope topology step, with decoys."""
from decomprepair import bit_role_repairs as _m


def args(rng):
    ty = rng.choice(["int", "u32", "s32", "unsigned int"] * 2 + ["short", "u8"])
    names = rng.sample(["a", "b", "c", "d", "m"], rng.randint(3, 5))
    decls = [f"    {ty} {x};" for x in names] + ["    int r;"]
    stmts = []
    for n in names:
        w, mk = rng.choice(names), rng.choice(names)
        stmts.append(f"    {n} = {rng.choice(['k', 'k + 1', 'p << 2', 'k * 4', 'g()'])};")
        r = rng.random()
        if r < .5:
            stmts.append(f"    r = ({n} & {mk}) == {mk};")
        elif r < .65:
            stmts.append(f"    r = ({w} & {n}) == {n};")
        elif r < .8:
            stmts.append(f"    if (({n} & {mk}) == {mk}) {{ g(); }}")
        stmts.append(rng.choice([f"    use({n});", f"    q = {n} + 1;", f"    work({n}, k);"]))
        if rng.random() < .15:
            stmts.append("    do { r = r << 1; } while (0);")
        if rng.random() < .1:
            stmts.append("    g();")
    if rng.random() < .1:
        stmts.insert(rng.randint(0, len(stmts)), f"    use({names[0]});")
    src = ("typedef unsigned int u32;\ntypedef int s32;\ntypedef short s16;\ntypedef unsigned char u8;\n" * (rng.random() < .93)
           + "int f(int k, int p) {\n    int q;\n" + "\n".join(decls) + "\n" + "\n".join(stmts) + "\n    return r;\n}\n")
    x = rng.random()
    if x < .08:
        src = src.replace("{\n", "{\n    volatile int v;\n", 1)
    elif x < .14:
        src = src.replace("use(", "use(&", 1)
    header = rng.choice(["", "", "", "typedef unsigned int u32;\n", "#define m 1\n", "typedef int s32;\ntypedef unsigned char u8;\n"])
    arch = rng.choice(["mips"] * 20 + ["x86", "ppc", None, "foo"])
    language = rng.choice(["c"] * 40 + ["cpp", None])
    bits = rng.choice([32] * 40 + [16, None])
    return [src, "f" if rng.random() < .97 else "g", header, arch, language, bits]


FUNCTIONS = {"bit_role_repairs.variants": args}
WRAPPERS = {"bit_role_repairs.variants": lambda s, n, h, arch, language, bits: _m.variants(s, n, h, arch, language=language, int_bits=bits)}
