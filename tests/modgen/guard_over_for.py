"""Generators for guard_over_for (tests/module_diff.py): a guarded block of invariant reads and a counted for loop."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]


def source(rng, name):
    bound = rng.choice(["n", "n", "n", "cnt", "cnt", "count", "(u8) q", "p[1]", "n[2]", "n->cnt"])
    guard = rng.choice([f"{bound} != 0", f"{bound} != 0", f"{bound}", f"0 < {bound}", f"{bound} > 0", f"{bound} != 1", f"{bound} == 0"])
    decl_unsigned = rng.choice(["u8", "u32", "u8", "unsigned int", "u16", "s32"])
    bn = bound.replace("n[2]", "n").replace("n->cnt", "n").replace("p[1]", "p").replace("(u8) q", "q")
    bn = bn if bn.isidentifier() else "q"
    names = rng.sample(["a", "b", "c"], rng.randint(0, 2))
    reads = [f"        {v} = {rng.choice(['A', 'B', 'G', 'sp'])};" for v in names]
    if rng.random() < .1:
        reads.append(f"        {rng.choice(['a', 'i'])} = 0;")
    cnt = rng.choice(["i", "k"])
    use = " + ".join(names) if names else "1"
    stmts = rng.choice([f"            acc += {use} * {cnt};", f"            acc = {use} + acc;", f"            acc ^= {use};", f"            acc += {use};"] * 4 + [f"            t[{cnt}] = {use};", f"            foo({use});", f"            *p = {use};", f"            acc = {use}; {cnt}2 = 1;"])
    init_inside = rng.choice(["", "", f"        {cnt} = 0;\n"])
    cond = rng.choice([f"{cnt} < {bound}"] * 5 + [f"{cnt}<{bound}", f"{cnt} <= {bound}"])
    step = rng.choice([f"{cnt}++"] * 4 + [f"++{cnt}", f"{cnt} += 1"])
    forinit = rng.choice([""] * 6 + [f"{cnt} = 0"])
    loop = f"        for ({forinit}; {cond}; {step}) {{\n{stmts}\n        }}"
    block = "\n".join(reads) + "\n" + init_inside + loop
    zero = rng.choice([f"    {cnt} = 0;\n"] * 5 + ["", f"    {cnt} = 1;\n"])
    decls = "".join(f"    s32 {v};\n" for v in names) + f"    s32 {cnt};\n    s32 acc;\n"
    pre = f"{decl_unsigned} {bn};\n" if rng.random() < .8 else ""
    after = rng.choice(["", "", "", "    return 0;", f"    z = {names[0]};" if names else "", " else { x = 2; }"])
    stray = rng.choice(["", "", "", "", "", "", "", common.c_text(rng, 3), "    goto out;"])
    head = f"void {name}({decl_unsigned} {bn}, s32 *p)"
    return f"{pre}{head} {{\n{decls}{zero}    if ({guard}) {{\n{block}\n    }}\n{after}\n{stray}\n}}\n"


def header(rng):
    return rng.choice(["", "", "extern u8 cnt;", "u8 count;", "/* u8 cnt; */", "extern int n;", "u16 q;"])


def args(rng):
    name = rng.choice(NAMES)
    a = [source(rng, name if rng.random() < .95 else "other"), name]
    if rng.random() < .6:
        a.append(header(rng))
    return a


FUNCTIONS = {"guard_over_for.variants": args}
