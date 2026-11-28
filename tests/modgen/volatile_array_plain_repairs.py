"""Generators for volatile_array_plain_repairs (tests/module_diff.py): `extern volatile T name[N];` used only indexed."""
from . import common

NAMES = ["func_80001000", "reset", "f"]
ARRS = ["table", "D_80002000", "buf", "slots"]


def decl(rng, a):
    t = rng.choice(["s16", "u8", "unsigned char", "struct S *", "s32"])
    n = rng.choice(["4", "", "0x10", "N + 1"])
    return rng.choice([f"extern volatile {t} {a}[{n}];", f"extern {t} volatile {a}[{n}];", f"  extern  volatile\t{t}  {a} [{n}] ;",
                       f"extern {t} {a}[{n}];", f"volatile {t} {a}[{n}];", f"extern volatile {t} {a};"])


def use(rng, a):
    return rng.choice(["{a}[i] = 0;", "x = {a}[0] + 1;", "{a} [ 2 ] = 1;", "f({a});", "p = &{a}[1];", "p = & {a};", "x.{a} = 1;", "q = {a}\n  [3];", "{a}[{a}[0]] = 1;"]).format(a=a)


def variants(rng):
    name = rng.choice(NAMES)
    arrs = rng.sample(ARRS, rng.randint(1, 4))
    decls = [decl(rng, a) for a in arrs]
    body = [use(rng, rng.choice(ARRS)) for _ in range(rng.randint(0, 6))]
    pre = rng.choice(["", "/* extern volatile s16 table[4]; */\n"])
    src = pre + "\n".join(decls) + "\nvoid %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))
    if rng.random() < .1:
        src += decl(rng, rng.choice(ARRS)) + "\n"
    if rng.random() < .05:
        src = common.c_text(rng, 6)
    return [src, name]


FUNCTIONS = {"volatile_array_plain_repairs.variants": variants}
