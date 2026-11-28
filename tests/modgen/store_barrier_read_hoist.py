"""Generators for store_barrier_read_hoist (tests/module_diff.py): pointer stores followed by `if (local.field ...)` with struct locals whose members are address-taken."""

FIELDS = ["out40", "count", "flags", "ptr"]
TYPES = ["s32", "u8", "unsigned int", "void *", "s16 ", "Foo *", "int"]
STORES = ["p->flags &= ~4;", "*(s32 *)q = 1;", "p->x = y;", "*r |= 2;", "if (a) p->z = 1;", "return p->k = 2;", "x = 3;", "p->v += 1;", "*(u8*)p = 0;"]
CONDS = ["{v}.{f} != 0 && p->b", "!{v}.{f}", "( {v}.{f} == 1)", "p->b && {v}.{f}", "{v}.{g} > 2", "(!{v}.{f}) || z", "{v}.{f}"]


def source(rng, name):
    v = rng.choice(["locals", "st"])
    fields = rng.sample(FIELDS, 3)
    f, g = fields[0], fields[1]
    members = "".join(f"        {rng.choice(TYPES)} {x};\n" if rng.random() < .85 else "" for x in fields)
    decl = f"    struct {rng.choice(['', 'Tag '])}{{\n{members}    }} {v};\n" if rng.random() < .9 else f"    int {v};\n"
    parts = []
    for _ in range(rng.randint(1, 3)):
        parts.append("    " + rng.choice(STORES) + rng.choice(["\n", "\n\n", "  \n"]) + "    if (" + rng.choice(CONDS).format(v=v, f=f, g=g) + ") {\n        bar();\n    }")
    addr = f"    func(&{v}.{f});\n" if rng.random() < .85 else ""
    extra = "    int " + f + "_early;\n" if rng.random() < .05 else ""
    return f"void {name}(Foo *p) {{\n{decl}{extra}{addr}" + "\n".join(parts) + "\n}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"store_barrier_read_hoist.variants": args}
