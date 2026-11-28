"""Generators for register_repairs (tests/module_diff.py): repeated field comparisons with a dead temp, and byte-pointer table loads."""
from . import common

FIELDS = ["p->x", "q.y", "p -> x", "a->b", "p->count"]


def compare_block(rng):
    f = rng.choice(FIELDS)
    gap = rng.choice(["    a = 1;\n", "    b += 2;\n", "    foo(1);\n", "    while (a) a--;\n", "", "    ;\n"])
    cmp_ = lambda: f"    if ({rng.choice([f, f, f.replace(' ', '')])} {rng.choice(['<', '<=', '>', '>=', '=='])} {rng.choice(['1', '0x10', '7'])}) {{ x = 1; }}\n"
    n = rng.randint(1, 3)
    return cmp_() + "".join(gap + cmp_() for _ in range(n - 1))


def table_block(rng):
    t = rng.choice(["u8", "s8", "char", "unsigned char", "s32"])
    inner = rng.choice([f"*((({t} **) (base + 0x10)))", f"*(({t} **)(base + 16))", f"*(({t} **) ( tab + 4 ))"])
    idx = rng.choice(["i", "j", "k"])
    return rng.choice([f"    v = ({inner} + {idx});\n", f"    w = (({inner}) + {idx}) + 1;\n", f"    v = ( ({inner}) + {idx} );\n",
                       f"    v = ({inner} + ({idx}));\n", f"    v = ({idx} + {inner});\n"])


def source(rng, name):
    decls = "".join(f"    {rng.choice(['s32', 'u32', 'int', 'unsigned int', 'u8'])} {v};\n" for v in ["tmp", "t2", "a", "b"] if rng.random() < .8)
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(rng.choice([compare_block, table_block, compare_block])(rng))
        if rng.random() < .5:
            parts.append(rng.choice(["    tmp = 3;\n", "    t2 = tmp + 1;\n", "    t2 = 0;\n", "    tmp == 3;\n", "    a = t2;\n"]))
    if rng.random() < .1:
        parts.append(common.c_text(rng, 4) + "\n")
    pre = rng.choice(["", "", "#define X 1\n"]) if rng.random() < .1 else ""
    vol = "    volatile int z;\n" if rng.random() < .04 else ""
    return f"{pre}void {name}(void) {{\n{decls}{vol}{''.join(parts)}}}\n"


def args(rng):
    name = rng.choice(["func_80001000", "foo"])
    return [source(rng, name if rng.random() < .95 else "other"), name, rng.choice(["mips", "x86", "ppc", "arm", "thumb", "mips", "sh", "z80", ""])]


def unwrap_args(rng):
    t = rng.choice(["x", "(x)", "((x))", "( (a) + (b) )", "(a)(b)", "(x", "x)", "  ((*p))  ", "()", "(( ))", common.c_text(rng, 5)])
    return [t]


FUNCTIONS = {"register_repairs.variants": args, "register_repairs.unwrap": unwrap_args}
