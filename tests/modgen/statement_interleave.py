"""Generators for statement_interleave (tests/module_diff.py): the module's own test sources (a run of independent assignments,
an increment followed by a flag reset, a counter reset ahead of setup calls) with runs, dependencies, calls, volatile and
macros varied."""
from . import common

RUN = '''void f(Obj *o, Bone *b, Mtx *m) {
    f32 tx;
    f32 ty;
%(lines)s    use(&sp, tx, ty);
}
'''
LINES = ["    o->p.x = 1;\n", "    sp.x = m->t.x + o->pos.x;\n", "    tx = b->b.x;\n", "    sp.y = m->t.y + o->pos.y;\n",
         "    ty = b->b.y;\n", "    ty = tx + 1;\n", "    mm = m;\n", "    t2 = d + 2;\n", "    z = e;\n", "    x = g();\n", "    y++;\n",
         "    sp.z = sp.x;\n", "    tx = ty;\n", "    q = a ? b : c;\n", "    if (x) {\n", "    }\n", "    return 1;\n", "    w = 0;\n",
         "  odd = 1;\n", "\n", "    /* c */ k = 2;\n"]
INCREMENT = '''int f(void) {
    volatile int *p;
    int counter;
    int found;
next:
    counter++;
%(gap)s
    found = 0;
    if (*p) goto next;
    return found + counter;
}'''
DEFER = """void f(void) {
    s32 counter;
%(pre)s    counter = %(zero)s;
    setup();
    prepare(lookup(1));
    configure(7);
%(more)s    do {
        observe(counter);
        counter += 1;
    } while (counter < 4);
}"""
EDITS = [("    setup();", "    setup(counter);"), ("    counter = 0;", "    keep(&counter);\n    counter = 0;"), ("s32 counter;", "volatile s32 counter;"),
         ("s32 counter;", "s32 counter, other;"), ("    configure(7);", "    configure(7); // c"), ("    configure(7);", "    configure(7); x = 1;"),
         ("counter += 1;", "counter++;"), ("counter += 1;", "counter += 2;"), ("    do {", "    if (x) do {"), ("    do {", "    {\n    s32 counter;\n    do {"),
         ("next:\n", "if (*p)\n"), ("return found + counter;", "return *(&counter);"), ("int counter;", "volatile int counter;"),
         ("int found;", "long found;"), ("int found;", "int found = 1;"), ("    found = 0;", "    found = 1;"), ("    found = 0;", "    counter = 0;"),
         ("    counter++;", "    counter++; /* c */"), ("    counter++;", "    counter = counter + 1;"), ("\n\n    found", "\n    found"),
         ("    found = 0;", "\tfound = 0;"), ("int f(void) {", "#define X 1\nint f(void) {")]


def variants(rng):
    r = rng.random()
    header = ""
    if r < .5:
        n = rng.randint(2, 9)
        lines = "".join(rng.choice(LINES[:9] + LINES[:9] + LINES[9:]) for _ in range(n))
        src, name = RUN % {"lines": lines}, "f"
        if rng.random() < .08:
            src = src.replace("f32 tx;", "volatile f32 tx;")
    elif r < .68:
        src, name = INCREMENT % {"gap": rng.choice(["", "\n", "\n\n", "    // c\n"])}, "f"
    elif r < .96:
        src = DEFER % {"pre": rng.choice(["", "", "    other = 1;\n"]), "zero": rng.choice(["0", "0", "1"]),
                       "more": rng.choice(["", "    extra();\n", "    more(1);\n    again(2);\n"])}
        name = "f"
        header = rng.choice(["", "", "#define setup() setup_impl(counter)", "#define other 1", "#define prepare(x) y"])
    else:
        src, name = common.c_text(rng, 12), "f"
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, name if rng.random() < .97 else "g", rng.choice(["mips", "mips", "mips", "mips", "x86", "arm"]), "", header]


FUNCTIONS = {"statement_interleave.variants": variants}
