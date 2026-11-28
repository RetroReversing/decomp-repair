"""Generators for pure_inline_literal (tests/module_diff.py): `inline static T f(T a) { return EXPR; }` helpers called on literals."""

EXPRS = ["-arg0", "~arg0", "arg0 + 1", "arg0 << 2", "(arg0 << 3) | 1", "arg0 * 3 - 7", "arg0 & 0xFF", "(u8)(arg0 + 200)", "arg0 >> 1",
         "arg0 ^ 0x55u", "-(arg0)", "(s16)arg0 * 1000", "arg0 + y", "arg0 / 2", "arg0 % 3", "arg0 ** 2", "arg0 * arg0", "(8)arg0", "(unsigned  int)arg0",
         "arg0 << -1", "arg0 - - 1", "arg0 - -arg0", "1 2", "arg0\n + 1", "(arg0\n + 1)", "arg0 << 40", "arg0 * 0x7FFFFFFF * 0x7FFFFFFF", "0x7fffffffUL + arg0",
         "- ~arg0", "((arg0))", "arg0()", "arg0 |\n", "010 + arg0", "arg0 >> 200"]
TYPES = ["int", "int", "unsigned char", "u8", "s16", "u16", "unsigned int", "short", "s32", "u32", "signed char", "unsigned  short", "long"]
LITERALS = ["1", "2", "0", "7", "-1", "- 3", "0x10", "0xFFu", "255", "+4", "100L", "65535", "-0x8000", "00", "1u", "0x7fffffff"]


def args(rng):
    helpers = []
    for i in range(rng.choice([1, 1, 1, 2])):
        ty = rng.choice(TYPES)
        pty = ty if rng.random() < .7 else rng.choice(TYPES)
        kw = rng.choice(["inline static", "static inline", "static", "inline", "__inline", "static __inline__"])
        nm = "inline_fn" if i == 0 else "other_fn"
        helpers.append(f"{kw} {ty} {nm}({pty} arg0)\n{{\n  return {rng.choice(EXPRS)};\n}}\n")
    names = ["inline_fn", "other_fn"]
    stmts = []
    for _ in range(rng.randint(0, 5)):
        n = rng.choice(names[:len(helpers)] + ["inline_fn"])
        lit = rng.choice(LITERALS)
        lhs = rng.choice(["a", "state", "b[2]"])
        stmts.append(rng.choice([f"{lhs} = {n}({lit});", f"{lhs} = 3 - {n}({lit});", f"{lhs} = 3 * {n} ( {lit} );", f"{lhs} = {n}(x);",
                                 f"{lhs} = x.{n}({lit});", f"{lhs} = {n}({lit}) + {n}({lit});", f"{lhs} = -{n}({lit});", f"{lhs} = a<{n}({lit});"]))
    caller = "int f(void)\n{\n  int state;\n  " + "\n  ".join(stmts) + "\n  return state;\n}\n"
    extra = rng.choice(["", "", "int g(int x)\n{\n  return inline_fn(x);\n}\n", "int g(void)\n{\n  return inline_fn(5);\n}\n", "// inline_fn(1)\n"])
    pre = "typedef short s16;\nextern s16 a;\n"
    if rng.random() < .3:
        return [pre + caller + "\n" + "\n".join(helpers) + extra, rng.choice(["f", "f", "g"])]
    return [pre + "\n".join(helpers) + "\n" + caller + extra, rng.choice(["f", "f", "g"])]


FUNCTIONS = {"pure_inline_literal.variants": args}
