"""Generators for arm_result_local: `v = load; if (c1) v -= a; else if (c2) v -= b; else v += d; dst = v;` chains."""


def arm(rng, v):
    op = rng.choice(["-=", "+=", "-=", "+=", "*=", "|=", "<<=", ">>=", "="] if rng.random() < .3 else ["-=", "+="])
    x = rng.choice(["8", "quarter", "a + b", "0x10", "-1", "w->k", "(a)", "x ? 1 : 2", "n - 1"] + ([v] if rng.random() < .1 else []))
    return f"{v} {op} {x};"


def args(rng):
    clean = rng.random() < .65
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    v = rng.choice(["v", "val", "tmp"])
    ty = rng.choice(["s32", "int", "u8", "s16", "unsigned int", "unsigned  char", "float"])
    n = rng.choice([2, 3, 3, 4])
    brace = rng.random() < .5
    lines = []
    for i in range(n):
        head = "if (c1)" if i == 0 else (f"else if (c{i + 1})" if i < n - 1 else "else")
        if i == n - 1 and rng.random() < .1:
            head = f"else if (c{i + 1})"
        a = arm(rng, v if rng.random() < .93 else "z")
        lines.append(f"    {head} {{ {a} }}" if brace else f"    {head}\n        {a}")
    dst = rng.choice(["w->field", "*p", "out", "q.x"] if clean else ["w->field", "a == b", "q.x", "a < b"])
    store = rng.choice([f"    {dst} = {v};", f"    {dst} = {v};", f"    {dst} = z;", f"  {dst} = {v} ;"])
    decl = rng.choice([f"    {ty} {v};\n", f"    {ty} {v} = 0;\n", f"    {ty} {v};\n", f"  {ty}  {v};\n", ""])
    taken = rng.choice(["", "", "", "", "", "    int result;\n", "    int result_value;\n    int arm_result;\n"])
    post = rng.choice(["", "", "", "", "", f"    use({v});\n", f"    {v} = 3;\n", f"    {v} == 3;\n", "    x->v = 1;\n"])
    pre = rng.choice([f"    {v} = w->field;\n", f"    {v} = w->field;\n", f"    {v} = 1;\n"])
    if rng.random() < .08:
        pre += "    volatile int q;\n"
    src = f"void {name}(struct W *w, int a, int b, int c1, int c2, int c3) {{\n{decl}{taken}{pre}" + "\n".join(lines) + f"\n{store}\n{post}}}\n"
    return [src, name if rng.random() < .95 else "g"]


FUNCTIONS = {"arm_result_local.variants": args}
