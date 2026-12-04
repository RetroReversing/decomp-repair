"""Generators for pointer_value_split (tests/module_diff.py): a pointer captured from a field address, then stored into a member."""

EXTRA = ["observe(p);", "observe(p);", "observe(p);", "e->value = p;", "if (v->field) { observe(p); } else { observe(p); }",
         "{ observe(p); }", "observe(&p);", "p = &v->other;", "p++;", "(p) = &v->other;", "p += 1;", "goto end;", "__asm(\"nop\");",
         "MUTATE();", "MUTATE;", "REMEMBER();", "__builtin_object_size(p, 0);", "struct V *p;", "if (v) { e->value = p; }",
         "case 1: observe(p);", "void nested(void) { p = &v->other; }", "{ void *other, *p; p = &v->other; observe(other); }",
         "auto &alias = p;", "g(p, p);", "h(q, p);", "e->q = q;", "do { observe(p); } while (0);", "lab: observe(p);", "int x = 1;"]
HEADERS = ["", "", "", "", "", "", "#define MUTATE p = &v->other", "#define MUTATE() (p = &v->other)", "#define REMEMBER() save(&p)",
           '#include "private.h"', "void mutate(void *&value);", "struct X { void operator=(void *); };", "extern \"C\" void k(void);"]
FLAGS = [[]] * 12 + [["-DCHANGE_P=1"], ["-x", "c++"], ["-O2"], ["-std=c++11"], ["-include", "x.h"]]


GOOD = ["observe(p);", "observe(p);", "{ observe(p); }", "if (v->field) { observe(p); } else { observe(p); }", "g(p, p);", "h(q, p);",
        "do { observe(p); } while (0);", "__builtin_object_size(p, 0);", "int x = 1;"]


def args(rng):
    clean = rng.random() < .75
    if clean:
        ptr = rng.choice(["void *p;"] * 5 + ["struct V *p;", "u8 *p;", "void *p, *q;", "void *p;\n    void *q;"])
        init = rng.choice(["do { p = &v->field; } while (0);"] * 3 + ["p = &v->field;", "p = &v->a.b;"])
        extra = lambda: rng.choice(GOOD)
        header, flags = rng.choice(HEADERS[:6] * 3 + HEADERS), rng.choice(FLAGS[:12] * 3 + FLAGS)
        if rng.random() < .8:
            header, flags = "", []
        store = rng.choice(["e->value = p;"] * 6 + ["e->value.x = p;"])
        mid = "\n    ".join(extra() for _ in range(rng.choice([0, 1, 1, 2, 3])))
        mid2 = "\n    ".join(extra() for _ in range(rng.choice([0, 0, 1])))
        src = (f"struct V {{ int field; int other; }};\nstruct E {{ void *value; }};\nvoid observe(void *);\nvoid f(struct V *v, struct E *e) {{\n"
               f"    {ptr}\n    {init}\n    {mid}\n    {store}\n    {mid2}\n}}\n")
        return [src, rng.choice(["f"] * 20 + ["g"]), header, flags]
    ptr = rng.choice(["void *p;", "void *p;", "void *p;", "struct V *p;", "u8 *p;", "int p;", "void *p = 0;", "void *__split_p;\n    void *p;",
                      "void *p, *q;", "void *p;\n    void *q;"])
    init = rng.choice(["do { p = &v->field; } while (0);"] * 4 + ["p = &v->field;", "p = &v->a.b;", "if (v) do { p = &v->field; } while (0);",
                                                              "p = v;", "p = &v;", "p = &v->field; p = &v->other;"])
    store = rng.choice(["e->value = p;"] * 3 + ["e->value.x = p;", "e->value = q;", "e.value = p;", "*e = p;"])
    mid = "\n    ".join(rng.choice(EXTRA) for _ in range(rng.choice([0, 1, 1, 2])))
    mid2 = "\n    ".join(rng.choice(EXTRA) for _ in range(rng.choice([0, 0, 1])))
    src = (f"struct V {{ int field; int other; }};\nstruct E {{ void *value; }};\nvoid observe(void *);\nvoid f(struct V *v, struct E *e) {{\n"
           f"    {ptr}\n    {init}\n    {mid}\n    {store}\n    {mid2}\n}}\n")
    return [src, rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS), rng.choice(FLAGS)]


FUNCTIONS = {"pointer_value_split.variants": args}
