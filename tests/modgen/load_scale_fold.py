"""Generators for load_scale_fold (tests/module_diff.py): a loaded local, some statements, then `m *= K;`."""

LOADS = ["*p", "p[1]", "p->x", "q->a.b", "*(p + 2)", "(*p)", "x + 1", "p[i] + p[j]", "sizeof(*p)", "m + *p", "*p++", "a ? *p : 1", "arr[1]->n", "7"]
MIDS = ["foo(2);", "x = 4;", "y = m;", "*q = 1;", "if (z) {", "goto L;", "m = 1;", "bar(p);", "return;", "k++;", "case 1:", "t = *p;", ""]
FACTORS = ["3", "6", "0x10", "2u", "7L", "k", "1 + 2", "4"]
KINDS = ["s32", "int", "unsigned int", "u32", "long", "u8", "unsigned", "signed int", "s16"]


def arm(rng, m):
    lines = [f"    {m} = {rng.choice(LOADS)};"]
    for _ in range(rng.randint(0, 4 if rng.random() < .8 else 11)):
        lines.append("    " + rng.choice(MIDS))
    lines.append(f"    {m} *= {rng.choice(FACTORS)};" if rng.random() < .9 else f"    {m} += 3;")
    return "\n".join(lines)


def source(rng, name):
    ms = rng.sample(["m", "n", "len"], rng.randint(1, 2))
    decls = "".join(f"    {rng.choice(KINDS[:6] if rng.random() < .9 else KINDS)} {m};\n" for m in ms for _ in range(2 if rng.random() < .05 else 1))
    body = "\n".join(arm(rng, rng.choice(ms)) for _ in range(rng.randint(1, 3)))
    amp = f"    sink(&{ms[0]});\n" if rng.random() < .1 else ""
    return f"void {name}(u8 *p) {{\n{decls}{amp}{body}\n}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"load_scale_fold.variants": args}
