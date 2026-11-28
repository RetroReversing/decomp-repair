"""Generators for flag_positive_and.variants (tests/module_diff.py): a 0/1 flag joined by `&` to a comparison."""
CMP = ["(count & 0x3F) == 0", "x != 3", "x < 4", "x >= y", "!x", "a && b", "(x >> 2) > 1", "x - y", "x"]


def variants(rng):
    flag = rng.choice(["found", "seen", "f1"])
    typ = rng.choice(["s32", "u32", "int", "u8", "s16", "float"])
    init = rng.choice([" = 0", "", " = 1", " = 2", " = 0 "])
    writes = [rng.choice(["found = 1;", "found = 0;", "found = x;", "found += 1;", "found++;", "found = 1 ;", "found |= 1;", "found = (x == 2);"])
              for _ in range(rng.randint(0, 3))]
    if rng.random() < .75:
        writes = [w for w in writes if w in ("found = 1;", "found = 0;", "found = 1 ;")] or ["found = 1;"]
    cond = rng.choice(CMP)
    lead = rng.choice(["if (", "if (", "y = ", "return ", "if (z + ", "if (! ", "if ((", "while ("])
    stmt = "%s%s & (%s)" % (lead, flag if rng.random() < .96 else "other", cond)
    if lead.startswith(("if", "while")):
        stmt += rng.choice([")", ")", "))", ") {"])
    else:
        stmt += ";"
    extra = rng.choice(["", "", "    p = &found;\n", "    ++found;\n", "    q = x.found;\n"])
    src = "void func(s32 x)\n{\n    %s %s%s;\n%s%s    %s\n}\n" % (
        typ, flag, init, "".join("    " + w.replace("found", flag) + "\n" for w in writes), extra, stmt)
    if rng.random() < .05:
        src = src.replace("&", "&&", 1)
    return [src, "func" if rng.random() < .96 else "zz"]


FUNCTIONS = {"flag_positive_and.variants": variants}
