"""Generators for case_pointer_prefetch (tests/module_diff.py)."""
NAME = "func_80001234"


def variants(rng):
    ind = "    "
    lines = ["%sGfx *tmp;" % ind]
    if rng.random() < .7:
        lines.append("%stmp = arg0->next;" % ind)
    if rng.random() < .6:
        lines.append("%sidx = tmp->state;" % ind)
    arms = []
    for i in range(rng.randint(1, 3)):
        base = rng.choice(["arg0", "tmp", "arg1"])
        off = rng.choice(["0x50", "80", "0x1C"])
        ty = rng.choice(["void *", "struct Foo *", "Bar *", "s32 *", "int"])
        shape = rng.randrange(3)
        if shape == 0:
            e = "(*(%s*)((char *)(%s) + %s))" % (ty, base, off) if False else "*((%s*) (((char *) %s) + %s))" % (ty + "*", base, off)
        elif shape == 1:
            e = "*(%s*) ((u8 *) %s + %s)" % (ty + "*", base, off)
        else:
            e = "M2C_FIELD(%s, %s*, %s)" % (base, ty + "*", off)
        tail = rng.choice([" = 0;", "->unk4 = 0;", " = 1;", "->x++;"])
        stmt = ("(%s)%s" % (e, tail)) if tail.startswith("->") and shape != 2 else e + tail
        extra = rng.choice(["", "", "        arg0 = next;\n", "        tmp += 1;\n"])
        arms.append("    case %d:\n%s        %s\n        break;" % (i, extra, stmt))
    if rng.random() < .5:
        lines.append("%sfoo = bar;" % ind)
    lines.append("%sswitch (idx) {\n%s\n%s}" % (ind, "\n".join(arms), ind))
    src = "void %s(Gfx *arg0, Gfx *arg1) {\n%s\n}\n" % (NAME, "\n".join(lines))
    if rng.random() < .05:
        src = src.replace("tmp", "__repair_prefetch", 1)
    return [src, NAME if rng.random() < .95 else "zz"]


FUNCTIONS = {"case_pointer_prefetch.variants": variants}
