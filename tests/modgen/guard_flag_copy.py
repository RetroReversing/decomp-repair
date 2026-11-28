"""Generators for guard_flag_copy (tests/module_diff.py): early-return guards on byte-sized flags set by 0, 1 or a comparison."""
from . import common

FLAGS = ["done", "clipped", "bad", "flag", "skip"]
TYPES = ["s32", "int", "unsigned int", "u8", "unsigned char", "signed int", "u32"]
WRITES = ["0", "1", "a < 0", "b >= c", "a == b", "x != 3", "a << 1", "a ? 1 : 0", "2", "a && b", "a<0", "(a < 0)", "-1", "p->x < 4"]


def source(rng):
    flags = rng.sample(FLAGS, rng.randint(1, 2))
    ind = rng.choice(["    ", "    ", "\t"])
    out = ["void f(s32 a, s32 b) {"]
    for fl in flags:
        init = rng.choice(["", "", " = 0", " = 1", " = 2"])
        out.append(f"{ind}{rng.choice(TYPES)} {fl}{init};" if rng.random() < .93 else f"{rng.choice(TYPES)} {fl};")
    for _ in range(rng.randint(1, 6)):
        fl = rng.choice(flags)
        r = rng.random()
        if r < .35:
            out.append(f"{ind}{fl} = {rng.choice(WRITES[:6] * 4 + WRITES)};")
        elif r < .5:
            out.append(f"{ind}if (a < {rng.randint(0, 3)}) {{ {fl} = {rng.choice(WRITES[:6])}; }}")
        elif r < .55:
            out.append(f"{ind}{rng.choice(['++', '--', ''])}{fl}{rng.choice(['++', '--', ' += 1', ' |= 2', ' <<= 1', ''])};")
        elif r < .6:
            out.append(f"{ind}foo(&{fl});")
        else:
            shape = rng.choice(["if ({v})\n{i}    return;", "if ({v} != 0) {{\n{i}    return;\n{i}}}", "if ({v})\n{i}{{\n{i}    return 1;\n{i}}}",
                                "if ({v}) {{ x = 1; return; }}", "if ({v} != 0)\n{i}    return a;", "if ({v}) return;", "if ({v} == 0)\n{i}    return;"])
            out.append(ind + shape.format(v=fl, i=ind))
        if rng.random() < .15:
            out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"guard_flag_copy.variants": variants}
