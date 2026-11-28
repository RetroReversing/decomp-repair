"""Generators for clamp_narrow_store: `t = E; if (t < 0) t = 0; else if (t >= 256) t = 255; dst = t;` with mutations."""

def args(rng):
    t = rng.choice(["t", "t", "total"])
    typ = rng.choice(["s32", "s32", "int", "u32", "unsigned int", "s16", "unsigned  short", "u8", "float", "signed int", "unsigned"])
    expr = rng.choice(["a - b", "x->v - y", "total2 + 1", "(a * 3) - b", "foo(a)", "a++", "a == b", f"{t} + 1", "a ? b : c", "a & 3", "p[2] - q", "a - b - c"])
    if rng.random() < .5:
        lo = rng.choice(["if (%s < 0) %s = 0;", "if (%s < 0) { %s = 0; }", "if ( %s<0 )\n        %s = 0;", "if (%s <= 0) %s = 0;"])
        lo = lo % (t, t)
    else:
        lo = f"if ({t} < 0) {{ {t} = 0; }}"
    hi = rng.choice([f"else if ({t} >= 256) {t} = 255;", f"else if ({t} > 255) {{ {t} = 255; }}", f"else if ({t} > 255) {t} = 255;", f"else {t} = 255;"])
    dst = rng.choice(["p->scroll", "*q", "arr[i]", "d", "a->b == 2", "x <= y"])
    later = rng.choice(["", "", f"if ((u8) {t} > 3) go();", f"y = (unsigned char){t};", f"y = {t};", f"{t} = 5;", f"z.{t} = 1;", f"if ((u8){t}.x) go();"])
    before = rng.choice(["", "", f"{t} = 9;", f"w = {t};"])
    decl = rng.choice([f"{typ} {t};", f"{typ} {t} = 0;", f"{typ} w, {t};", f"{typ} {t}, w;"])
    name = rng.choice(["f"] * 19 + ["g"])
    extra = rng.choice(["", "", "int clamped;", "int byte_clamp, clamped_byte;"])
    body = f"    {decl}\n    {extra}\n    {before}\n    {t} = {expr};\n    {lo}\n    {hi}\n    {dst} = {t};\n    {later}\n"
    if rng.random() < .05:
        body += "    goto out;\n"
    return [f"void f(int a) {{\n{body}}}\n".replace("void f", f"void {name if False else 'f'}"), name]


FUNCTIONS = {"clamp_narrow_store.variants": args}
