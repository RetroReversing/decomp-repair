"""Generators for staged_store_inline (tests/module_diff.py): `x0 = A; x1 = B; *p = x0; *p = x1;` with declarations, and spoilers."""
NAME = "run"


def variants(rng):
    k = rng.randint(1, 4)
    names = [f"x{i}" for i in range(k)]
    if rng.random() < .1 and k > 1:
        names[1] = names[0]
    ind = rng.choice(["  ", "    ", "\t"])
    exprs = [rng.choice(["p[1]", "q->a + 2", "foo(a, b)", "*r", "a == b", "7"]) for _ in names]
    tg = [rng.choice(["*p", "q->f", "p[3]", "g"]) for _ in names]
    decls = "".join(f"{ind}s32 {n};\n" for n in dict.fromkeys(names) if rng.random() < .92)
    assigns = "".join(f"{ind}{n} = {e};\n" for n, e in zip(names, exprs))
    st_names = list(names)
    if rng.random() < .1:
        st_names.reverse()
    stores = "".join(f"{ind}{t} = {n};\n" for t, n in zip(tg, st_names))
    mid = rng.choice(["", "", f"{ind}use({names[0]});\n", f"{ind}y = 0;\n"])
    tail = rng.choice(["", f"{ind}z = 1;\n", f"{ind}{names[-1]} = 2;\n"])
    src = f"void {NAME}(s32 *p)\n{{\n{decls}{assigns}{mid if rng.random() < .3 else ''}{stores}{tail}}}\n"
    return [src, NAME]


FUNCTIONS = {"staged_store_inline.variants": variants}
