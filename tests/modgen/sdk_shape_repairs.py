"""Generators for sdk_shape_repairs (tests/module_diff.py)."""
NAME = "osSetThreadPri"


def variants(rng):
    rec = rng.choice(["OSMesgQueue", "Obj", "Foo"])
    field = rng.choice(["words", "buf", "data"])
    ftype = rng.choice(["u32 *", "void *", "unsigned int *", "u32 *", "s32 *", "u32"])
    vol = "volatile " if rng.random() < .08 else ""
    other = rng.choice(["s32 count;", "u8 pad[4];", ""])
    decl = "typedef struct %s {\n  %s%s %s;\n  %s\n} %s;\n" % (rng.choice(["", "tag"]), vol, ftype, field, other, rec)
    if rng.random() < .1:
        decl = "typedef struct { u32 x; } Other;\n"
    hdr = rng.choice(["", "", "", "#define %s 1\n" % rng.choice([rec, "obj", field]), "static void decomp_word_setter_0(void);"])
    where = rng.choice(["source", "source", "header"])
    p = rng.choice(["obj", "q"])
    stmts = []
    f2 = field if rng.random() < .85 else "other"
    for _ in range(rng.randint(0, 3)):
        ty = rng.choice(["u32", "unsigned int", "unsigned  int", "s32"])
        stmts.append("    ((%s *)%s->%s)[%d] = %s;" % (ty, p if rng.random() < .9 else "z", f2 if rng.random() < .9 else field, rng.choice([0, 1, 1, 2]), rng.choice(["val", "0", "x1"])))
    if rng.random() < .1:
        stmts.append("    asm(\"nop\");")
    sig = "void %s(%s *%s, u32 val)" % (NAME, rec, p)
    fn = "%s {\n%s\n}\n" % (sig, "\n".join(stmts))
    pre = "int before;\n"
    if where == "source":
        src = pre + decl + fn
        header = hdr
    else:
        src = pre + fn
        header = decl + hdr
    return [src, NAME if rng.random() < .95 else "zz", header]


FUNCTIONS = {"sdk_shape_repairs.variants": variants}
