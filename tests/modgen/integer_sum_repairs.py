"""Generators for integer_sum_repairs (tests/module_diff.py): `p = (i * 4) + base;` pointer sums."""


def rhs(rng):
    return rng.choice(["(i * 4) + base", "base + (i * 4)", "(u8 *) arg1 + i * 5", "(char*)arg1 + 3", "a + b", "(i & 0xFFFF) * 4 + base", "base + foo(i)", "x++ + base",
                       "(void *)(i + base)", "base + i + 1", "i + \"s\"", "+ base", "base +", "(s8 *) base + n", "base + base", "i += base", "(i + j) + base", "k + (m + base)", "(u8 *) q + i"])


def args(rng):
    name = rng.choice(["f"] * 19 + ["g"])
    decl = rng.choice(["void *base, s32 arg1", "u8 *base, s32 arg1", "s32 base, u8 *arg1"])
    locs = "".join(f"    {t} {n};\n" for t, n in [("u8", "*p"), ("void", "*q"), ("s32", "i"), ("int", "*r")] if rng.random() < .8)
    stmts = "\n".join(f"{rng.choice(['    ', '', '\t'])}{rng.choice(['p', 'q', 'r', 'i', 'z'])} = {rhs(rng)};" for _ in range(rng.randint(1, 4)))
    return [f"void {name}({decl}) {{\n{locs}{stmts}\n}}\n", rng.choice([name] * 19 + ["h"])]


def split_args(rng):
    return [rng.choice([rhs(rng), "a + +b", "a +", "a ++ b", "a +=b + c", "(a + b) + c", "a + b + c", "a\t+ (b + c)", "(a + b", " + a", "a + (b", "a+ b"])]


FUNCTIONS = {"integer_sum_repairs.variants": args, "integer_sum_repairs._split_sum": split_args}
