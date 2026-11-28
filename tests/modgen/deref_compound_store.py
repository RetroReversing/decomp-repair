"""Generators for deref_compound_store (tests/module_diff.py): `*p = *p + k;` style statements."""


def stmt(rng):
    place = rng.choice(["*p", "p->x", "a[i]", "*(s32 *)q", "(*p)", "s->f[2]", "(*(u32 *)(base + 8))", "v", "*p"])
    opn = rng.choice(["+", "-", "|", "&", "^", "*", "<<"])
    k = rng.choice(["1", "0x10", "-2", "x", "q->y", "(a + b)", "1.5f", "3u", "(a", "foo(1)", "a + b", "y++"])
    shape = rng.choice([
        f"{place} = {place} {opn} {k};",
        f"{place} = ({place}) {opn} {k};",
        f"{place} = (s32){place} {opn} {k};",
        f"{place} = (s32)({place}) {opn} {k};",
        f"{place} = ((s32)({place}) {opn} {k});",
        f"{place}  =  {place.replace(' ', '')}{opn}{k};",
        f"{place} = {k} {opn} {place};",
        f"{place} = {place};",
        f"{place} == {place} {opn} {k};",
        f"static int {place} = {place} {opn} {k};",
        f"{place} = ({place} {opn} {k}) {opn} 1;",
    ])
    return "    " + shape


def args(rng):
    body = "\n".join(stmt(rng) for _ in range(rng.randint(1, 4)))
    return [f"void f(int *p) {{\n{body}\n}}\n", rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"deref_compound_store.variants": args}
