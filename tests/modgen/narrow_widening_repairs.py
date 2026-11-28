"""Generators for narrow_widening_repairs (tests/module_diff.py): m2c-shaped functions with narrow locals, parameters and u8 modes."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
NARROW = ["s8", "u8", "s16", "u16", "unsigned char", "signed  char", "short", "unsigned short", "char", "unsigned\n short", "s32", "u32"]


def stmt(rng, v):
    return "    " + rng.choice([
        f"{v} = 1;", f"{v} = 0x3;", f"{v} = 2;", f"{v} = 9 + 1;", f"{v}++;", f"{v} += 2;", f"x = {v} + 1;", f"y = {v};",
        f"if ({v} != (*(u8 *) &z)) {{ x = 1; }}", f"if ({v} == (*(unsigned char *) p)) {{ x = 2; }}",
        f"arr[(u16) ({v} + 2)] = 0;", f"arr[{v}] = 1;", f"arr[(s8) ({v})] = 1;", f"p = &{v};", f"w = {v} >> 8;", f"w = {v} >> 3;",
        f"w = {v} >> 0x10;", f"w = ({v}) >> 00012;", f"{v} = {v} - 1;", f"q = (s8) {v};", f"q = (u16) ({v} + 2) < 2;", f"{v} = func_80001240();",
        f"{v} = 0x1;", common.c_text(rng, 4)])


def source(rng, name):
    params = []
    for i in range(rng.randint(0, 3)):
        params.append(f"{rng.choice(NARROW)} {rng.choice(['arg0', 'a', 'b', 'c'])}{i}")
    head = f"void {name}({', '.join(params) or 'void'})"
    locs = []
    names = [p.split()[-1] for p in params] or ["q"]
    for i in range(rng.randint(0, 4)):
        n = rng.choice(["temp", "var", "v", "m"]) + str(i)
        locs.append(rng.choice(["    ", "\t", "    register "]) + rng.choice(NARROW[:10] + ["u8", "u8", "u8"]) + rng.choice([" ", "  ", "\n "]) + n + ";")
        names.append(n)
    stmts = [stmt(rng, rng.choice(names)) for _ in range(rng.randint(0, 8))]
    if rng.random() < .1:
        stmts.append(rng.choice(["    asm(\"nop\");", "    x = sizeof(u8);", "#define A 1"]))
    body = "\n".join(locs + stmts)
    brace = rng.choice([" {", "\n{"])
    pre = rng.choice(["", "", "/* { */\n", "u8 g;\n"])
    return f"{pre}{head}{brace}\n{body}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .93 else "other"), name]


FUNCTIONS = {"narrow_widening_repairs.variants": args}
