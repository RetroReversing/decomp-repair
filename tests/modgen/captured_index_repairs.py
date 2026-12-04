"""Generators for captured_index_repairs.variants: scaled array subscripts of dead u32 indexes, local pointers dead after their last use, indexed
stores through a pointer parameter, constant-count `do { ... i++; } while (i < N);` loops and `v = a & expr;` masks."""
from modgen.wave21a_common import header


def snippet(rng, idx, ints, ptrs):
    r = rng.random()
    i = rng.choice(idx)
    a, b = rng.choice(ints), rng.choice(ints)
    p = rng.choice(ptrs)
    if r < .2:
        return rng.choice([f"tab[{i} * 4] = {a};", f"{a} = tab[{i} * 2];", f"tab[{i} * 8] = tab[{i} * 8] + 1;", f"{a} = tab[{i} * 16];", f"{a} = tab[{i} * 3];", f"{a} = tab [ {i}*4 ];",
                           f"use(tab[{i} * 4]);", f"{a} = {i} + tab[{i} * 2];"])
    if r < .35:
        return rng.choice([f"{p}[0] = {a};", f"{a} = {p}[1];", f"use({p});", f"{p} = 0;", f"{a} = *{p};", f"{a} = {p}[2] + {b};", f"if ({p}) {{\n use({a});\n }}", f"{p} = {a} + {p};"])
    if r < .5:
        return rng.choice([f"words[tbl[1]] = {a};", f"words[tbl[0]] = {a} + 1;", f"words[tbl[{rng.randint(0, 9)}]] = {b};", f"words[tbl[2]] += 1;", f"words[tbl[3]] = words[tbl[3]];"])
    if r < .72:
        n = rng.choice(["4", "8", "3", "0", "40000", "1", "100"])
        inner = rng.choice([f"{a} = {a} + 1;", f"use({a});", f"tab[{i}] = {b};", f"{a} += {i};", "if (x) { break; }", f"{i} = 2;", f"use({i});"])
        tail = rng.choice([f"{i}++;"] * 5 + [f"{i}--;", "x++;"])
        return f"{i} = 0;\n    do {{\n        {inner}\n        {tail}\n    }} while ({i} < {n});"
    if r < .9:
        rest = rng.choice([f"({b} + 1)", f"({b} | 3)", f"-({b})", b, "mask", "(1 << 4)", f"({b} + f(1))", "(a b)", f"({b} & {a})"])
        v = rng.choice(ints)
        return f"{v} = {a} & {rest};"
    return rng.choice(["use(1);", "x++;", "return;", f"{a} = 1;"])


def src(rng):
    idx = ["i", "k"]
    ints = ["a", "b", "j"]
    ptrs = ["p", "q"]
    decl = ""
    for n in idx:
        decl += f"    {rng.choice(['u32'] * 5 + ['s32', 'unsigned int', 'u16'])} {n};\n"
    for n in ints:
        decl += f"    {rng.choice(['u32', 's32', 'int', 'u32'])} {n};\n"
    for n in ptrs:
        decl += f"    {rng.choice(['s32 *', 's32 *', 'u32 *', 'char *', 'u8 *', 'void *'])}{n};\n"
    body = [snippet(rng, idx, ints, ptrs) for _ in range(rng.randint(1, 5))]
    if rng.random() < .3:
        body.insert(rng.randint(0, len(body)), rng.choice(["if (x) {\n        use(a);\n    }", "p = &a;", "switch (x) {\n    case 1:\n        use(1);\n    }", "l1:", "goto l1;", "q = tab;"]))
    params = rng.choice(["s32 x, s32 *tab, s32 *words, s32 *tbl", "s32 x, s32 *tab, s32 *words, s32 *tbl", "s32 x, u32 *tab, int *words, s32 *tbl"])
    text = f"void h({params}) {{\n{decl}" + "".join(f"    {b}\n" for b in body) + "}\n"
    r = rng.random()
    if r < .04:
        text = text.replace("{\n", "{\n    asm(\"nop\");\n", 1)
    elif r < .08:
        text = "#define use(a) a\n" + text
    elif r < .1:
        text = text.replace("use(", "USE(")
    if rng.random() < .8:
        text = text.rstrip("\n")
    return text


def args(rng):
    return [src(rng), rng.choice(["h"] * 24 + ["z"]), rng.choice(["", "", "#define mask 3\n", "#define use(a) a\n", "void use(int a);\n"])]


FUNCTIONS = {"captured_index_repairs.variants": args}
