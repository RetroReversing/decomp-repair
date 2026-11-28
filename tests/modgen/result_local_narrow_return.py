"""Generators for result_local_narrow_return (tests/module_diff.py): word locals that are only returned (directly or cast) in a narrow or word function."""
NAME = "func_80001234"


def variants(rng):
    narrow = rng.choice(["s8", "u8", "s16", "u16", "char", "unsigned char", "short", "unsigned short", "signed char"])
    wide = rng.choice(["s32", "u32", "int", "unsigned int", "signed int"])
    word_fn = rng.random() < .3
    ret = "s32" if word_fn else narrow
    cast = f"({narrow}) " if (word_fn or rng.random() < .3) else ""
    loc = rng.choice(["pos", "var_v0", "res"])
    other = rng.choice(["i", "var_a1"])
    lines = [f"    {wide} {loc};", f"    {rng.choice(['s32', 'int'])} {other};", f"    {loc} = 0;"]
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice([f"    {loc} = {other};", f"    {loc} += 2;", f"    {loc}++;", f"    {other} = {loc};", f"    use({loc});", f"    {loc} = {other} + 1;",
                                 f"    p->{loc} = 1;", f"    x = ({loc} = 3);", f"    g(&{loc});", f"    {loc} == 1;", f"    if ({loc}) {{ return {loc}; }}"]))
        if rng.random() < .2:
            lines.append(f"    {other}++;")
    lines.append(rng.choice([f"    return {cast}{loc};", f"    return ({cast}{loc});", f"    return {loc};", f"    return {loc} + 1;", f"    return {cast}{other};"]))
    if rng.random() < .15:
        lines.insert(rng.randint(1, len(lines) - 1), f"    {rng.choice(['s32', 'u32'])} {rng.choice(['t', 'q'])};")
    brace = rng.choice([" {", "\n{"])
    src = f"{ret} {NAME}(s32 arg0){brace}\n" + "\n".join(lines) + "\n}\n"
    return [src, NAME if rng.random() > .03 else "zz"]


FUNCTIONS = {"result_local_narrow_return.variants": variants}
