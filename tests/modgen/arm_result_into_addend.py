"""Generators for arm_result_into_addend.variants: two-arm sums into a result local, stored after the join."""
TYPES = ["s32", "u32", "int", "unsigned", "unsigned int", "s16", "u8", "short", "char", "unsigned short"]


def site(rng, k):
    r, off, lo, hi = f"result{k}", f"off{k}", f"low{k}", f"high{k}"
    names = [r, off, lo, hi]
    decl = []
    for n in names:
        t = rng.choice(["s32"] * 5 + TYPES)
        if n == r and rng.random() < .5:
            t = rng.choice(TYPES)
        decl.append(f"    {t} {n};")
    a1, b1 = (off, lo) if rng.random() < .7 else (lo, off)
    a2, b2 = (off, hi) if rng.random() < .7 else (hi, off)
    if rng.random() < .1:
        b2 = lo
    r2 = r if rng.random() > .05 else "other"
    used = r if rng.random() > .05 else off
    place = rng.choice(["obj->x", "*(s16 *)p", "*(u8 *)(p + 4)", "q[3]", "gVar"])
    cast = rng.choice(["", "", "", "(s16)", "(u8) ", "(s32)", "( u16 )"])
    uses = [f"    {r} = 0;" if rng.random() < .03 else "", f"    foo(&{off});" if rng.random() < .05 else ""]
    later = rng.choice(["", "", f"    {off} = 1;", f"    use({off});", f"    {off}++;", f"    {off} == 2;"])
    cond = rng.choice([f"{lo} < {hi}", f"(a(b({lo})) < {hi})", f"f({lo}, (g({hi})))"])
    sp = rng.choice(["\n", " ", "\n    "])
    code = (f"    {off} = span * roll() / 32767;\n    if ({cond}) {{{sp}{r} = {a1} + {b1};{sp}}} else {{{sp}{r2} = {a2} + {b2};{sp}}}\n"
            f"    {place} = {cast}{used};\n{later}\n")
    return decl, "\n".join(u for u in uses if u) + code


def variants(rng):
    decls, codes = [], []
    for k in range(rng.choice([1, 1, 1, 2, 3, 9])):
        d, c = site(rng, k)
        decls += d
        codes.append(c)
    if rng.random() < .05:
        decls = decls[:1] + decls
    src = "void f(void) {\n" + "\n".join(decls) + "\n" + "".join(codes) + "}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"arm_result_into_addend.variants": variants}
