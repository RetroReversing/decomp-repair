"""Generators for narrow_parameter_wide_copy (tests/module_diff.py): narrow parameters read more than once, with casts."""


def variants(rng):
    kinds = ["s16", "u16", "s8", "u8", "short", "unsigned short"] * 2 + ["s16", "u16", "s8", "u8", "short", "unsigned short", "char", "unsigned  char", "signed short", "s32", "int", "f32"]
    p = rng.choice(["arg0", "idx"])
    params = [f"{rng.choice(kinds)} {p}"]
    if rng.random() < .4:
        params.append(rng.choice(["s32 arg1", "u8 flag", "void *q", "s16 other"]))
    if rng.random() < .5:
        params.reverse()
    sig = ", ".join(params) if rng.random() < .97 else rng.choice(["void", ""])
    reads = []
    casts = ["(u16)", "(s8)", "(s32)", "(u32)", "(int)", "( unsigned  char )", "(s16)", "(unsigned short)", "(float)", "(signed int)"]
    for _ in range(rng.randint(1, 4)):
        reads.append(rng.choice([f"    t = {rng.choice(casts)} {p};", f"    t = {rng.choice(casts)}{p};", f"    t = {p} * 6;", f"    if (({rng.choice(casts)} {p}) & 0xF) {{ u(); }}",
                                 f"    t = {p} + 1;"] * 8 +
                                [f"    {p} = 5;", f"    {p} += 1;", f"    {p}++;", f"    ++{p};", f"    use(&{p});", f"    t = a & {p};", f"    t = {p}->x;"]))
    if rng.random() < .1:
        reads.append(f"    t = {p}_in;")
    if rng.random() < .05:
        reads.insert(0, "    asm(\"nop\");")
    src = f"void f({sig})\n{{\n" + "\n".join(reads) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"narrow_parameter_wide_copy.variants": variants}
