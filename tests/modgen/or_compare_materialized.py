"""Generators for or_compare_materialized (tests/module_diff.py): if/while conditions with `|` beside parenthesised comparisons."""
NAME = "run"

TERMS = ["((flags >> 3) & 1)", "(count >= 7U)", "(n < 3)", "(a == b)", "(x)", "(p->f != 0)", "(a << 2 > b)", "(s32)(y)", "(a < b && c)", "(a <= b ? 1 : 0)",
         "(a = b)", "(v >> 1)", "f(a, b)", "(a > 1) ^ (b > 2)", "(a >= 0)"]
OPS = ["|", "|", "|", "||", "&", "^", "|="]


def variants(rng):
    parts = [rng.choice(TERMS)]
    for _ in range(rng.randint(0, 3)):
        parts += [rng.choice(OPS), rng.choice(TERMS)]
    cond = " ".join(parts)
    kw = rng.choice(["if", "if", "while"])
    if rng.random() < .4:
        cond = f"a && (({cond}) == 0)"
    extra = ""
    if rng.random() < .3:
        extra = f"\n  if (z) {{ y = {rng.choice(TERMS)} | {rng.choice(TERMS)}; }}"
    if rng.random() < .15:
        extra += "\n  int truth;"
    src = f"void {NAME}(int a)\n{{\n  {kw} ({cond}) {{ a = 1; }}{extra}\n}}\n"
    return [src, NAME]


FUNCTIONS = {"or_compare_materialized.variants": variants}
