"""Generators for decision_address_repairs.variants: MIPS functions with s16 locals and `x = y - 12;`, a typedef'd record with an
`if (p->tag == 3) {..} else {..}` decision, and repeated `if (p->entries[p->sel[0]].flags & 4) {` selector loads (reloads between them),
with macros, directives, volatile and breaks mixed in so that each repair fires or is refused."""

REC = ("typedef struct Rec {{ {ty} tag; u16 sel[4]; Entry entries[8]; }} Rec;\n")


def src(rng):
    ty = rng.choice(["s32", "s32", "int", "u8", "s16"])
    header = "typedef signed short s16;\ntypedef unsigned short u16;\ntypedef int s32;\ntypedef unsigned char u8;\n"
    if rng.random() < .15:
        header = header.replace("typedef signed short s16;\n", "")
    header += "typedef struct Entry { u32 flags; u32 a; } Entry;\n" + REC.format(ty=ty)
    if rng.random() < .1:
        header += "#define BAIL return\n"
    decls = ["Rec *base", "s32 n"]
    locs = [rng.choice(["s16 h;", "short h;", "s16 h, k;", "s32 h;"]), rng.choice(["Rec *p = base;", "Rec *p = base;", "Rec *p;", "struct Rec *p = base;"]), rng.choice(["Rec *q;", ""])]
    body = []
    if rng.random() < .8:
        body.append(rng.choice(["h = n - 12;", "h = k - 0x10;", "k = h - 7;", "h = n - 40000;"]))
    guard = rng.choice(["flags", "flags"])
    mask = rng.choice(["4", "0x8", "1"])
    sel = "if (p->entries[p->sel[0]].%s & %s) {" % (guard, mask)
    reps = rng.choice([1, 2, 3, 3, 4])
    if rng.random() < .35:
        r = rng.choice(["base", "q", "r2"])
        r2 = r if rng.random() < .85 else "other"
        blk = rng.choice([" use(1); ", " bar(); "])
        body.append("if (n) {")
        body.append(sel + blk + "}")
        body.append("}")
        body.append(f"p = {r};")
        body.append(sel + blk + "}")
        body.append(f"p = {r2};")
        body.append(sel + blk + "}")
        reps = 0
    for _ in range(reps):
        body.append(sel + rng.choice([" use(1); ", " use(p->a); ", " bar(); "]) + "}")
        body.append(rng.choice(["p = q;", "p = base;", "", "use(2);"]))
    if rng.random() < .6:
        cond = rng.choice(["p->tag", "n", "h", "p->tag", "p->nope"])
        arms = rng.choice([("a();", "b();"), ("a();", "if (n) { c(); }"), ("a(); break;", "b();"), ("x = y ? 1 : 2;", "b();")])
        body.append(f"if ({cond} == {rng.choice(['3', '0x10', '7u'])}) {{ {arms[0]} }} else {{ {arms[1]} }}")
    if rng.random() < .1:
        body.append("BAIL;")
    if rng.random() < .08:
        body.insert(1, "volatile s32 vv;")
    if rng.random() < .08:
        body.insert(0, "#if 1")
    text = f"void f({', '.join(decls)}) {{\n" + "".join(f"    {l}\n" for l in locs if l) + "".join(f"    {b}\n" for b in body) + "}\n"
    if rng.random() < .08:
        text = "#define LOCAL 1\n" + text
    return text, header


def args(rng):
    s, h = src(rng)
    return [s, rng.choice(["f"] * 20 + ["nope"]), rng.choice(["mips"] * 9 + ["arm", None]), h if rng.random() < .85 else ""]


FUNCTIONS = {"decision_address_repairs.variants": args}
