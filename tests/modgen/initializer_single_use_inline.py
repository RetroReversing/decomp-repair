"""Generators for initializer_single_use_inline: `T x = E;` read once by the next statement, with the refusals (calls, volatile, reads
elsewhere, address-of, control statements, double stores) and extern headers that fix the global's type."""
TYPES = ["s32", "s32", "u8", "int", "f32", "Vtx *", "u16", "unsigned char", "char *"]
EXPRS = ["gCount", "gCount", "gA + 4", "gB * 2", "f(1)", "g_vol", "D_80001000", "&gDots[2]", "gA[i]", "(u8) gCount", "i++", "x = 1", "-gCount", "gA > 3"]
USES = ["verts = &((Vtx *) gDots)[{x}];", "out = {x} + 1;", "return {x};", "out = {x};", "if ({x}) out = 1;", "h({x});", "out = {x} + {x};", "out = &{x};",
        "{x} = 3;", "out = ((Vtx *) gDots)[{x}];", "out = arr[{x}] + other;", "out = {x}++;", "a = b = {x};", "out = (u8) {x};", "while ({x}) {{ out = 1; }}", "goto {x};",
        "out[{x}] = {x};", "out &= {x};", "out = p->{x};", "out = a & {x};", "out = a && {x};"]
HEADERS = ["extern s32 gCount;\nextern s32 gA;\n", "extern u8 gCount;\nextern s32 gA;\n", "extern volatile s32 gCount;\n", "extern s32 gCount;\nextern f32 gB;\n", "", "extern  int   gCount ;\n",
           "extern unsigned char gCount;\n", "extern s32 g_vol;\nextern volatile s32 g_vol2;\n", "typedef int s32;\n"]


def variants(rng):
    lines = ["Vtx *f(void) {", "    s32 i;", "    Vtx *verts;"]
    for _ in range(rng.choice([1, 1, 2, 3])):
        t, e = rng.choice(TYPES), rng.choice(EXPRS)
        x = rng.choice(["base", "base", "n", "idx"])
        pre = rng.choice(["", "", "", "    i = 0;\n", "    g();\n"])
        sep = rng.choice(["\n", "\n", "\n\n", " ", "\n    "])
        use = rng.choice(USES).format(x=x)
        lines.append(f"{pre}    {t} {x} = {e};{sep}    {use}")
        if rng.random() < .15:
            lines.append(f"    out = {x};")
    if rng.random() < .1:
        lines.insert(rng.randint(1, 3), rng.choice(["    volatile s32 vv;", "    asm(\"nop\");", "#if 1", "    { s32 z = gA;", "    }"]))
    if rng.random() < .15:
        lines.insert(2, "    if (c) {")
        lines.append("    }")
    lines.append("    return verts;")
    lines.append("}")
    src = "\n".join(lines) + "\n"
    args = [src, rng.choice(["f"] * 12 + ["zz"])]
    if rng.random() < .6:
        args.append(rng.choice(HEADERS))
        if rng.random() < .15:
            args.append(rng.choice([1, 2, 8]))
    return args


FUNCTIONS = {"initializer_single_use_inline.variants": variants}
