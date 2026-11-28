"""Generators for guarded_do_while_loop: `if (C) { [E *p = T;] [E v = X;] do { B } while (C2); }`."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    ind = rng.choice(["    ", "  ", "\t"])
    cond = rng.choice(["T[k] == c", "T[k] == c", "x < n", "H[c] != 0", "*p"])
    cond2 = cond if rng.random() < .8 else rng.choice([cond.replace("==", "!="), cond.replace(" ", ""), "T [ k ]  ==  c"])
    cond2 = cond2.replace("T[", "tp[") if (rng.random() < .5 and "T[" in cond2) else cond2
    decls = []
    if rng.random() < .7:
        decls.append(f"{ind}{ind}{rng.choice(['u32', 'int', 'unsigned int', 'f32'])} * tp = {rng.choice(['T', 'T', 'U', 'g()'])};")
    if rng.random() < .6:
        decls.append(f"{ind}{ind}{rng.choice(['u32', 's32', 'int'])} hb = {rng.choice(['1 << c', '1 << c', 'a + b', 'f(c)', 'c++', 'x = 1', '(int)(c)', 'c'])};")
    if rng.random() < .15:
        decls.append(f"{ind}{ind}u32 k2 = 3;")
    body = rng.choice(["h |= hb;", "h |= hb; tp[k]++;", "g(hb);", "hb = 3;", "hb++;", "g(tp);", "continue;", "if (x) break;", "h += hb + k2;", "tp = U;"])
    loop = f"{ind}{ind}do {{\n{ind}{ind}{ind}{body}\n{ind}{ind}}} while ({cond2.replace('tp[', 'tp[') if 'tp' in cond2 else cond2});"
    mid = "\n".join(decls)
    block = f"{ind}if ({cond}) {{\n" + (mid + "\n" if mid else "") + loop + f"\n{ind}}}"
    if rng.random() < .1:
        block += " else { g(); }"
    if rng.random() < .05:
        block = block.replace("do {", "volatile int v; do {")
    src = f"void {name}(int c, int k, int x, int n, int a, int b) {{\n{block}\n}}\n"
    header = rng.choice(["", "", "extern u32 T[];\n", "extern u32 T[10];\n", "extern s32 T[];\nextern u8 H[];\n", "extern f32 T [4];\n"])
    return [src, name if rng.random() < .95 else "g", header]


FUNCTIONS = {"guarded_do_while_loop.variants": args}
