"""Generators for flag_default_else (tests/module_diff.py): `done = 0; if (C) { ...; done = 1; }` shapes."""


def variants(rng):
    v = rng.choice(["done", "flag", "x"])
    out = []
    if rng.random() < .93:
        out.append(f"    {rng.choice(['', 'unsigned ', 'signed '])}{rng.choice(['s32', 'int', 'u8'])} {v};")
    for _ in range(rng.randint(1, 3)):
        k = rng.choice(["0", "0", "1", "-1", "0x10", "2u"])
        k2 = rng.choice(["1", "0", "0x2", "-3"])
        cond = rng.choice(["a != 1.0 && b != 1.0", "a", f"{v} == 0", "f(x, (y))", "(a > b)"])
        out.append(f"    {v} = {k};")
        head = f"    if ({cond})" + rng.choice([" {", "\n    {", " {"])
        body = rng.choice([[f"        scale(m);", f"        {v} = {k2};"], [f"        {v} = {k2};"], [f"        {v} = {k2};", "        z();"],
                           ["        if (q) {", "            w();", "        }", f"        {v} = {k2};"], [f"        {v}++;", f"        {v} = {k2};"],
                           ["        s(m)", f"        {v} = {k2};"], ["        // hi;", f"        {v} = {k2}; /* c */"],
                           [f"        if (q) {v} = 4;", f"        {v} = {k2};"]])
        out += [head] + body + ["    }"]
        if rng.random() < .15:
            out.append("    else { n(); }")
        if rng.random() < .3:
            out.append(rng.choice(["    other();", f"    use({v});", "    // gap"]))
    src = "void f(f32 a, f32 b)\n{\n" + "\n".join(out) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"flag_default_else.variants": variants}
