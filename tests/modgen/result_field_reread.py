"""Generators for result_field_reread: `m = call(); lvalue = m; callee(m, ...);` spans."""


def span(rng, var):
    lv = rng.choice(["p->marker", "obj[i].m", "*q", "g.field", "T_FIELD(p)", "x", "p->a = p->b", "r++", "(*s).t", "FOO(p)->m"])
    call = rng.choice(["spawn(slot)", "mk(1, 2)", "make()", "spawn(" + var + ")", "a.b(3)", "alloc(\n    4)"])
    third = rng.choice([f"init({var}, 0x30, 0x1B)", f"init({var})", f"init({var},1)", f"init(  {var} , 2)", f"init(1, {var})", f"init({var} + 1)"])
    lines = [f"    {var} = {call};", f"    {lv} = {var};", f"    {third};"]
    if rng.random() < .1:
        lines.insert(1, "    note();")
    return "\n".join(lines)


def after(rng, var):
    return rng.choice(["", "", f"    {var} = 0;", f"    use({var});", f"    {var} = {var} + 1;", f"    h(&{var});", f"    {var} == 3;"])


def source(rng):
    var = rng.choice(["m", "v"])
    decl = rng.choice([f"    u8 *{var};", f"    s32 {var};", f"    int a, *{var};", ""])
    spans = [span(rng, var) for _ in range(rng.choice([1, 1, 2, 3]))]
    parts = [decl]
    for sp in spans:
        parts.append(sp)
        a = after(rng, var)
        if a:
            parts.append(a)
        if rng.random() < .3:
            parts.append("    if (c) {\n" + span(rng, var) + "\n    }")
    tail = rng.choice(["\n}\n", "\n}"])
    return "void f(int c) {\n" + "\n".join(p for p in parts if p) + tail


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["z"])]


FUNCTIONS = {"result_field_reread.variants": args}
