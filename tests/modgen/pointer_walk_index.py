"""Generators for pointer_walk_index (tests/module_diff.py)."""
from .wave3_m_common import func


def pick(rng, good, bad):
    """Mostly a value the repair accepts, sometimes one it declines: both answers must occur."""
    return rng.choice(good) if rng.random() < .85 else rng.choice(bad)


def variants(rng):
    n, p, tab, cnt = rng.choice(["n", "i", "obj.n"]), rng.choice(["p", "q"]), rng.choice(["table", "D_80002000", "&tbl"]), rng.choice(["count", "len", "4"])
    ptype = pick(rng, ["void **", "s32 *", "u8 *", "struct S **", "unsigned char *"], ["int", "s32"])
    declp = pick(rng, [f"    {ptype} {p};\n", f"    {ptype}{p};\n", f"    {ptype} {p}, r;\n"], [""])
    decln = f"    s32 {n};\n" if "." not in n else ""
    init = pick(rng, [f"    {n} = 0;\n"], [f"    {n} = 1;\n", "", f"    {n} = 0; {n} += 2;\n"])
    setup = pick(rng, [f"    {p} = &{tab};\n", f"    {p} = {tab};\n"], [f"    {p} = {p} + 1;\n", f"    {p} = a == b;\n", ""])
    guard = rng.choice(["    if (count > 0) {\n", ""])
    guard_end = "    }\n" if guard else ""
    pstep = pick(rng, [f"{p} = {p} + 1;", f"{p} += 1;", f"{p}++;"], [f"{p} += 2;", ""])
    nstep = pick(rng, [f"{n} += 1;", f"{n}++;", f"{n} = {n} + 1;", f"++{n};"], [f"{n} += 2;"])
    reads = pick(rng, [f"x = *{p};", f"x = *({p});", f"x = *{p} + *{p};"], [f"x = {p}[0];", f"f({p});", f"x = **{p};"])
    cont = pick(rng, [""], ["if (x) continue;"])
    mid = pick(rng, ["", "g(x);"], [f"y = {n};"])
    order = [reads, mid, cont, pstep, nstep]
    if rng.random() < .1:
        rng.shuffle(order)
    body = "\n".join("        " + s for s in order if s)
    cmp = rng.choice(["<", "<", "!="])
    tail = f"    }} while ({n} {cmp} {cnt});\n"
    if rng.random() < .1:
        tail = f"    }} while ({n} {cmp} {cnt}) ;\n"
    src = func(rng, decln + declp + init + guard + setup + "    do {\n" + body + "\n" + tail + guard_end + rng.choice(["", f"    z = {p};\n"]))
    return [src, "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"pointer_walk_index.variants": variants}
