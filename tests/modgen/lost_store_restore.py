"""Generators for lost_store_restore: a draft where a hoisted field local is only ever assigned."""
NAMES = ["f", "func_80001234"]


def args(rng):
    name = rng.choice(NAMES)
    loc = rng.choice(["__repair_hoisted", "__repair_hoisted2", "__repair_hoisted_x"])
    field = rng.choice(["M2C_FIELD(p, void **, 0x48)", "M2C_FIELD (p, s32 *, 0x10)", "p->x", "M2C_FIELD(p, s32 *, 4) "])
    lines = ["    %s %s;" % (rng.choice(["void *", "s32", "u8 *", "struct S *"]), loc)]
    if rng.random() < .1:
        lines[0] = "    " + loc + ";"
    lines.append("    %s = %s;" % (loc, field))
    n = rng.choice([0, 1, 1, 2, 3])
    for _ in range(n):
        lines.append(rng.choice(["    if (a) { %s = v; }", "    %s = v + 1 ;", "    %s == 3;", "    x = %s;", "    %s=v;", "    %s = (a == 1);", "    foo(); %s = v;"]) % loc)
    if rng.random() < .15:
        lines.insert(1, "    %s2 = 5;" % loc if loc == "__repair_hoisted" else "    %s = 5;" % loc)
    if rng.random() < .1:
        lines.append("    r = %s;" % loc)
    body = "\n".join(lines) + rng.choice(["\n", ""])
    src = "void %s(void *p, int a, int v) {\n%s}\n" % (name, body)
    if rng.random() < .05:
        src = src.replace("\n}\n", "}\n")
    return [src, name if rng.random() < .96 else "zz"]


FUNCTIONS = {"lost_store_restore.variants": args}
