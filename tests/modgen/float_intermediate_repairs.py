"""Generators for float_intermediate_repairs (tests/module_diff.py): `variants` (a cast local then a product reading it once) and
`repeated_products` with evidence rows of each kind it recognises (multiply/convert chains with the interpolation source, swapped
product loads, swapped comparison loads, swapped float locals, a paired conversion), mixed with near-misses."""

TYPES = ["float", "f32", "double", "f64"]


def variants_args(rng):
    ty = rng.choice(TYPES)
    names = ["t", "u", "v"]
    decls = "".join(f"    {rng.choice([ty, ty, ty, rng.choice(TYPES)])} {n};\n" for n in names if rng.random() < .9)
    if rng.random() < .1:
        decls += "    int k;\n"
    atom = lambda: rng.choice(["a->n", "n", "m.x", "a . b", "a->b->c", "q"])
    fac = lambda: rng.choice(["s->f", "f", "s . g", "p->h->i"])
    cast = f"({rng.choice(TYPES)}) {atom()}"
    var = rng.choice(names)
    rhs = rng.choice([f"({fac()} * {var})", f"({fac()} * {var}) + c", f"d - ({fac()} * {var})", f"({fac()}*{var}) * 2", f"({var} * {var})", f"({fac()} * {var}) + {var}",
                      f"g({fac()} * {var})", f"({fac()} * {var}) ? 1 : 0", f"({fac()} * {var}) + (e * {var})", f"({fac()} * {var})"])
    lines = [rng.choice(["", "w = 1;", "t = 2.0f;", "{"]) if rng.random() < .3 else "",
             f"{var} = {cast};", rng.choice(["", "\n"]) + f"out->x = {rhs};",
             rng.choice(["", "", "use(t);", "r = u;", "v = 3;", "}"]),
             rng.choice(["", "", "use(" + var + ");", "z = " + var + ";"])]
    src = f"void func(struct S *s, struct A *a) {{\n{decls}" + "\n".join("    " + l for l in lines if l is not None) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("void func", "volatile int vv;\nvoid func")
    if rng.random() < .05:
        src = src.replace("    }", "    for (;;) {}")
    return [src, rng.choice(["func"] * 19 + ["zz"])]


def _interp(rng, w="w", a="A", b="B", i="i"):
    return rng.choice([f"((1.0f - {w}) * {a}[{i}] + {w} * {b}[{i}])", f"((1.0f - {w}) * {a}[{i}] + {w} * {b}[{i} + 1])",
                       f"( ( 1.0F - {w} ) * {a}[ {i} ] + {w} * {b}[ {i}+1 ] )"])


def _chain(rng, mark="r"):
    """A multiply / convert / transfer triple of rows that `_multiply_conversion_sites` counts (or nearly)."""
    regs = [f"$f{n}" for n in rng.sample([4, 6, 8, 10, 12, 14, 16, 18, 20, 22], 6)]
    f = lambda: rng.choice(regs)
    a, b, ca, cb, x, y = regs
    r = f"$t{rng.randint(0, 5)}"
    mul = lambda d: f"mul.s {d}, {x}, {y}"
    rows = [(mark, mul(a), mul(b)), (mark, f"trunc.w.s {ca}, {a}", f"trunc.w.s {cb}, {b}"), (mark, f"mfc1 {r}, {ca}", f"mfc1 {r}, {cb}")]
    if rng.random() < .15:
        rows[1] = (mark, f"trunc.w.s {ca}, {a}", f"trunc.w.s {cb}, {f()}")
    return rows


def scaled_scenario(rng):
    interp = _interp(rng)
    sites = [f"*p = (s32)(k * {interp} * 1.5f);", f"c = k * {interp};", f"*q = (s32)(c * {interp if rng.random() < .9 else _interp(rng)} * 2.0f);",
             f"{rng.choice(['r', 'r', 'r', '*r'])} = c * {interp} * 3.0f;"]
    if rng.random() < .15:
        sites[0] = sites[0].replace("(s32)(", "(")
    if rng.random() < .1:
        sites[1] = sites[1].replace("c =", "d =")
    final = ""
    if rng.random() < .5:
        final = f"    if (n) {{\n        *z = (s32)({_interp(rng)} * 4.0f);\n    }}\n" if rng.random() < .5 else f"    *z = (s32)({interp} * 4.0f);\n}}\n"
    middle = rng.choice(["", "    use(1);\n"])
    declared = [n for n in ["w", "k", "c", "r", "spare", "d"] if rng.random() < .97]
    decls = "".join(f"    f32 {n};\n" for n in declared)
    ext = rng.choice(["extern f32 A[];\nextern f32 B[];\n", "extern f32 A[];\nextern f32 B[];\n", "extern f32 A[];\n"])
    body = "".join(f"    {sites[0]}\n", ) + f"    {sites[1]}\n{middle}    {sites[2]}\n    {sites[3]}\n"
    src = ext + f"void func(s32 i, s32 *p, s32 *q, f32 *z) {{\n{decls}{body}{final}" + ("}\n" if not final.endswith("}\n") else "")
    if final and not final.endswith("}\n}\n") and final.endswith("    }\n"):
        src += ""
    rows = _chain(rng) + _chain(rng)
    if rng.random() < .1:
        rows = _chain(rng)
    return src, rows


def product_scenario(rng):
    o1, o2 = rng.choice([(8, 4), (4, 8), (8, 8), (0, 4)]), None
    o1, o2 = o1
    ra, rb = "$f4", "$f10"
    t = [f"lwc1 {ra}, {o1}($a0)", f"mul.s $f6, {ra}, $f8", f"lwc1 {rb}, {o2}($a{rng.choice([0, 0, 1])})", f"mul.s $f12, {rb}, $f14"]
    cand = t[2:] + t[:2]
    if rng.random() < .1:
        cand[1] = "mul.s $f12, $f10, $f16"
    rows = [(rng.choice("ri"), a, b) for a, b in zip(t, cand)]
    if rng.random() < .3:
        rows = [(" ", "nop", "nop")] + rows + [(" ", "nop", "nop")]
    decls = "".join(f"    f32 {n};\n" for n in ["d", "a", "b", "c", "e"] if rng.random() < .93)
    first, second = ("b", "a") if rng.random() < .85 else ("a", "b")
    fo1, fo2 = (o1, o2) if rng.random() < .85 else (o2, o1)
    src = (f"void func(void *arg0, void *arg1) {{\n{decls}    {first} = M2C_FIELD(arg0, f32 *, {fo1});\n    {second} = M2C_FIELD(arg0, f32 *, {fo2});\n"
           f"    {rng.choice(['', 'use(1);'])}\n    d = (a * c) - (b * e);\n}}\n")
    return src, rows


def compare_scenario(rng):
    o1, o2 = rng.choice([(8, 4), (4, 8), (0, 4), (8, 8)])
    t = [f"lwc1 $f4, {o1 if o1 else ''}($a0)", f"lwc1 $f6, {o2}($a1)"]
    rows = [(rng.choice("ri"), t[0], t[1]), ("r", t[1], t[0])]
    rows[0] = (rows[0][0], t[0], t[1])
    rows[1] = ("r", t[1], t[0])
    rows = [(rows[0][0], t[0], t[1]), ("r", t[1], t[0]), (" ", "c.lt.s $f4, $f6", "c.lt.s $f4, $f6")] if rng.random() < .85 else \
        [(rows[0][0], t[0], t[1]), ("r", t[1], t[0]), (" ", "c.lt.s $f6, $f4", "c.lt.s $f6, $f4")]
    decls = "".join(f"    f32 {n};\n" for n in ["loc", "other"] if rng.random() < .93)
    lb, rb = rng.choice([("a", "b"), ("a", "a")])
    src = (f"void func(void *a, void *b) {{\n{decls}    loc = M2C_FIELD({rb if rng.random() < .8 else 'b'}, f32 *, {o2});\n"
           f"    if (M2C_FIELD({lb}, f32 *, {o1 if rng.random() < .85 else 12}) < loc) {{\n        other = 1.0f;\n    }}\n}}\n")
    return src, rows


def swap_scenario(rng):
    ld = rng.choice(["$f6", "$f4"])
    add = "$f4" if ld == "$f6" else "$f6"
    sw = lambda s: s.replace("$f4", "@").replace("$f6", "$f4").replace("@", "$f6")
    rows_t = [f"add.s {add}, $f8, $f10", f"lwc1 {ld}, 8($a0)", f"c.eq.s {add}, $f12", rng.choice(["mul.s $f2, $f2, $f2", "nop"])]
    rows = [("r", a, sw(a)) for a in rows_t]
    if rng.random() < .15:
        rows[3] = ("r", rows_t[3], rows_t[3])
    if rng.random() < .1:
        rows[1] = ("x", rows_t[1], sw(rows_t[1]))
    decls = "".join(f"    f32 {n};\n" for n in ["s", "v", "z"] if rng.random() < .93)
    src = (f"void func(void *a, f32 x, f32 y) {{\n{decls}    s = {rng.choice(['x + y', 'x * y', 'x + 1.0f'])};\n    {rng.choice(['', 'z = 0;', 's = 0;'])}\n"
           f"    if (s != 0.0f) {{\n        v = M2C_FIELD(a, f32 *, {rng.choice([8, 8, 4])});\n    }}\n}}\n")
    return src, rows


def paired_scenario(rng):
    st = "$f6"
    rows = [(" ", "nop", "nop"), (" ", f"swc1 {st}, 16($sp)", f"swc1 {st}, 16($sp)"), (" ", "", "trunc.w.s $f8, " + st)]
    rows[1] = (" ", "swc1 $f4, 16($sp)", f"swc1 {st}, 20($sp)")
    rows += [(" ", "", "mfc1 $t0, $f8"), (" ", "", "mtc1 $t0, $f10"), (" ", "", "cvt.s.w $f10, $f10"),
             (" ", "c.lt.s $f4, $f12", "c.lt.s $f10, $f12")] if rng.random() < .8 else \
        [(" ", "", "mfc1 $t0, $f8"), (" ", "", "mtc1 $t0, $f10"), (" ", "", "cvt.s.w $f10, $f10"), (" ", "c.lt.s $f2, $f12", "c.lt.s $f4, $f10")]
    rows += [(" ", "mul.s $f2, $f4, $f14", f"mul.s $f2, {st}, $f14"), (" ", "mul.s $f16, $f4, $f14", f"mul.s $f16, {st}, $f14"),
             (" ", "mul.s $f18, $f4, $f14", "mul.s $f18, $f10, $f14")]
    if rng.random() < .15:
        rows.pop()
    decls = "".join(f"    f32 {n};\n" for n in ["saved", "val", "bound", "r1", "r2", "r3"] if rng.random() < .985)
    cast = rng.choice(["s32", "int"])
    src = (f"void func(f32 z, f32 w) {{\n{decls}    saved = val;\n    if ((val >= 0.0f) && ((({cast}) val) < bound)) {{\n        {rng.choice(['', 'q = 3;'])}\n"
           f"        r1 = z - (val * w);\n        r2 = z - (val * w);\n        r3 = z - ((({cast}) val) * w);\n    }}\n}}\n")
    if rng.random() < .1:
        src = src.replace("r3 = z", "val = 1; r3 = z")
    return src, rows


def repeated_args(rng):
    kind = rng.choice(["scaled", "scaled", "scaled", "product", "compare", "swap", "paired", "mixed"])
    if kind == "scaled":
        src, rows = scaled_scenario(rng)
    elif kind == "product":
        src, rows = product_scenario(rng)
    elif kind == "compare":
        src, rows = compare_scenario(rng)
    elif kind == "swap":
        src, rows = swap_scenario(rng)
    elif kind == "paired":
        src, rows = paired_scenario(rng)
    else:
        src, _ = scaled_scenario(rng)
        rows = [(rng.choice(" ri"), rng.choice(["nop", "mul.s $f4, $f6, $f8", "lwc1 $f4, 4($a0)"]), rng.choice(["nop", "mul.s $f6, $f4, $f8"])) for _ in range(rng.randint(0, 6))]
    if rng.random() < .03:
        src = "#include <x>\n" + src
    return [src, rng.choice(["func"] * 19 + ["zz"]), [list(r) for r in rows]]


FUNCTIONS = {"float_intermediate_repairs.variants": variants_args, "float_intermediate_repairs.repeated_products": repeated_args}
