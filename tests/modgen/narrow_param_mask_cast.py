"""Generators for narrow_param_mask_cast (tests/module_diff.py): `s16 id` masked with 0xFFFF / 0xFF in both operand orders."""
NAME = "run"
TYPES = ["s16", "short", "signed short", "signed short int", "s8", "signed char", "u16", "s32", "int", "unsigned short"]
MASKS = ["{p} & 0xFFFF", "0xFFFF & {p}", "{p} & 0xff", "0xFF & {p}", "{p}&0xFFFF", "{p} & 0xFFFF + 1", "x.{p} & 0xFF", "({p}) & 0xFF", "{p} & 0xFFFFF",
         "{p} & 0xFF == 0", "{p} & 0xFF(1)", "foo{p} & 0xFF", "0Xff&{p}", "{p} & 0xFFu"]


def variants(rng):
    ps = rng.sample(["id", "a", "idx", "q"], rng.randint(1, 3))
    args = ", ".join(f"{rng.choice(TYPES)} {p}" for p in ps)
    if rng.random() < .1:
        args += ", s32 *w"
    lines = []
    for _ in range(rng.randint(0, 4)):
        lines.append("    x = " + rng.choice(MASKS).format(p=rng.choice(ps)) + ";\n")
    head = rng.choice(["void %s(%s)\n{\n", "void %s(%s) {\n"]) % (NAME, args if rng.random() < .97 else "")
    src = head + "".join(lines) + "}\n"
    return [src, NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"narrow_param_mask_cast.variants": variants}
