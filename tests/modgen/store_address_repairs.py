"""Generators for store_address_repairs (tests/module_diff.py): scalar stores through `*(T *)((char *)base + index + K) = value;`."""

TYPES = ["s32", "u8", "s16", "int", "unsigned short", "s32", "u16", "float"]


def store(rng):
    ty = rng.choice(TYPES)
    base = rng.choice(["p", "arg0", "buf", "q", "9x"])
    index = rng.choice(["arg1 * 4", "tbl[i]", "*idx", "i", "a + b", "foo(i)", "i++", "(i << 2)", "tbl[i]", "arg1 * 4", "tbl[i] * 2", "*(s32 *)q", "x[i] + 1"])
    off = rng.choice(["8", "0x10", "4", "12", "0x4", "k", "(4)", "1u"])
    cast = rng.choice(["char", "u8", "s8", "unsigned char", "int", "char"])
    rhs = rng.choice(["v", "0", "0x20", "x + 1", "g", "7"])
    forms = [
        f"*({ty} *)(({cast} *){base} + {index} + {off}) = {rhs};",
        f"*({ty} *)((({cast} *){base} + {index}) + {off}) = {rhs};",
        f"*({ty} *)(({cast} *)({index} + {base}) + {off}) = {rhs};",
        f"*({ty} *)(({cast} *)({base} + {index}) + {off}) = {rhs};",
        f"*({ty}*)(({cast}*){base}+{index}+{off})={rhs};",
        f"*({ty} *)({index} + {off}) = {rhs};",
        f"*{base} = {rhs};",
        f"*({ty} *)(({cast} *){base} + {off}) = {rhs};",
        f"*(({ty} *)(({cast} *){base} + {index} + {off})) = {rhs};",
    ]
    good = [forms[1], forms[1], forms[1], forms[2].replace(" + {off}", ""), f"*({ty} *)((({cast} *){base} + {index}) + {off}) = {rhs};"]
    return rng.choice(good if rng.random() < .7 else forms)


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    body = "\n    ".join(store(rng) if rng.random() < .8 else rng.choice(["x = 1;", "y++;", "foo(x);"]) for _ in range(rng.randint(1, 6)))
    pre = rng.choice(["", "", "", "", "", "", "", "volatile int z;\n", "/* c */\n", "#define A 1\n"])
    inner = rng.choice(["", "", "", "", "", "#if 1\n"])
    fresh = rng.choice(["", "", "", "", "", "    int __repair_store_address;\n"])
    src = f"{pre}void {name}(s32 *arg0, s32 arg1) {{\n{inner}{fresh}    {body}\n}}\n"
    return [src, rng.choice([name] * 19 + ["h"]), rng.choice(["mips"] * 5 + ["ppc", "x86", "arm", "thumb", "sh4"])] if rng.random() > .03 else [src, name, None]


def split_args(rng):
    return [rng.choice(["a + b", "(a + b) + c", "[x + y] + z", "a", "a+b+c", "f(a + b)", ") + (", "  p  +  q  ", "+", "a +", "*(x) + 4"])]


FUNCTIONS = {"store_address_repairs.variants": args, "store_address_repairs.split_sum": split_args}
