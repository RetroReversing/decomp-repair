"""Generators for identical_statement_comove (tests/module_diff.py): arms and runs of plain one-line statements, some repeated."""

PLAIN = ["a = 1;", "b = c + 2;", "p->x = 3;", "*(u16 *)q = r;", "M2C_FIELD(p, u16 *, 4) = 5;", "x++;", "y = z;"]
ODD = ["foo(1);", "s32 t;", "if (a) b = 1;", "L1:", "label: a = 1;", "u8 v;", "return;", "volatile int w = 2;", "c = (u8) d;", "e = f ? 1 : 2;", "t->g = (s32 *) h;", "x::y = 1;", "k = 1; }"]


def run(rng, shared, ind):
    items = [rng.choice(PLAIN) for _ in range(rng.randint(0, 4))]
    for s in shared:
        if rng.random() < .85:
            items.insert(rng.randint(0, len(items)), s)
    if rng.random() < .25:
        items.insert(rng.randint(0, len(items)), rng.choice(ODD))
    return "\n".join(ind + i for i in items)


def args(rng):
    shared = rng.sample(PLAIN, rng.randint(1, 2))
    arms = rng.randint(2, 5)
    ind = rng.choice(["    ", "\t", "        "])
    body = ["    switch (n) {"] if rng.random() < .3 else []
    parts = []
    for k in range(arms):
        parts.append(f"    if (c{k}) {{\n{run(rng, shared, ind)}\n    }}")
    name = rng.choice(["f"] * 9 + ["g"])
    src = f"void {name}(int n) {{\n" + "\n".join(parts) + "\n}\n"
    if rng.random() < .1:
        src = "#define X 1\n" + src
    return [src, name]


FUNCTIONS = {"identical_statement_comove.variants": args}
