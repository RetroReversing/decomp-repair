"""Generators for init_store_before_loads (tests/module_diff.py)."""
TYPES = ["u8", "s8", "u16", "s16", "u32", "s32", "void **", "f32", "u64"]
BASES = ["p", "arg0", "temp_v0", "a_b", "x"]
VALUES = ["0", "0U", "0x4000AC44", "0x10U", "100", "7U", "NULL", "1.0f", "arg1", "-1"]
OTHER = ["", "    ", "\t", "    {", "    }", "    if (a) {", "    for (;;) {", "    foo();", "    // note", "    a = 1;"]


def store(rng, base):
    return "%s*((%s *) (((char *) %s) + 0x%s)) = %s;%s\n" % (rng.choice(["    ", "", "\t", "  "]), rng.choice(TYPES), base,
                                                              rng.choice(["8C", "5c", "f90", "0"]), rng.choice(VALUES), rng.choice(["", " ", "\t"]))


def load(rng, base):
    return "%s%s = *((%s *) (((char *) %s) + 0x%s));%s\n" % (rng.choice(["    ", "  "]), rng.choice(["a", "b", "var_1", "temp"]),
                                                              rng.choice(TYPES[:6] + ["u64"]), base, rng.choice(["BF", "9c", "0"]), rng.choice(["", " "]))


def variants(rng):
    lines = []
    bases = rng.sample(BASES, 2)
    for _ in range(rng.randint(1, 4)):  # runs
        if rng.random() < .8:
            lines.append(rng.choice(OTHER) + "\n")
        for _ in range(rng.randint(0, 3)):
            lines.append(load(rng, rng.choice(bases) if rng.random() < .8 else "q"))
        for _ in range(rng.randint(1, 5)):
            lines.append(store(rng, rng.choice(bases)) if rng.random() < .8 else rng.choice(OTHER) + "\n")
        if rng.random() < .3:
            lines.append(load(rng, rng.choice(bases)))
    src = "".join(lines)
    if rng.random() < .1:
        src = src.rstrip("\n")
    if rng.random() < .1:
        src = "void f(void) {\n" + src + "}\n"
    return [src, rng.choice([None, "func_80001000"]), rng.choice([None, "#define X 1\n"])]


FUNCTIONS = {"init_store_before_loads.variants": variants}
