"""Generators for ladder_result_narrow (tests/module_diff.py): the module's own test source (a nest of defaults for a result
`var_v0` chosen by bit tests, the last level in `do { } while (0)`, a `unsigned long long` function returning 0), with
levels, values, scopes, types, reads and returns varied."""
from . import common

TEMPLATE = '''s32 start(s32 *, s32, s32, s32);
extern s32 D_80100000;
%(ret)s setup(s32 *arg0, u16 arg1, u16 arg2, u32 arg3)
{
  s32 temp;
  %(type)s var_v0;
  D_80100000 = 1;
  temp = start(arg0, 0, 0, 0);
%(ladder)s  start(arg0, arg1 & 0xFFFF, arg2 & 0xFFFF, var_v0);
%(tail)s}
'''

EDITS = [("  start(arg0, arg1", "  var_v0 = 7;\n  start(arg0, arg1"), ("var_v0);\n", "var_v0 + 1);\n"), ("var_v0);\n", "var_v0 ? 1 : 0);\n"),
         ("var_v0;\n", "var_v0, other;\n"), ("  s32 temp;\n", "  s32 temp;\n  s32 var_v1;\n"), ("= 3;", "= 300;"), ("= 4;", "= 0x1F;"),
         ("= 2;", "= 010;"), ("= 2;", "= 2U;"), ("= 4;", "= -4;"), ("!(arg3 & 0x20000)", "!arg3"), ("!(arg3 & 0x20000)", "(arg3 & 0x20000)"),
         ("!(arg3 & 0x10000)", "!((arg3 & 0x10000))"), ("  start(arg0, arg1 & 0xFFFF", "  start(&var_v0, arg1 & 0xFFFF"),
         ("return 0;", "return temp;"), ("return 0;", "return 0; return 5;"), ("return 0;", "return 0x10;"), ("return 0;", ""),
         ("s32 temp;", "s32 temp, var_v0;"), ("  var_v0 = 2;\n", "  var_v0 = 2;\n  x = 1;\n"), ("s32 start", "typedef s32 q; s32 start"),
         ("do {", "do { var_v0 = 9;")]


def ladder(rng, levels, scope):
    vals = [rng.choice(["2", "3", "4", "0", "1", "5", "255", "256", "0x10", "7"]) for _ in range(levels + 1)]
    out, ind = "", "  "
    out += f"{ind}var_v0 = {vals[0]};\n"
    closers = []
    for i in range(levels):
        bit = f"arg3 & 0x{0x10000 << i:X}"
        cond = rng.choice([f"!({bit})", f"!({bit})", f"!({bit})", f"!(({bit}))", f"! ({bit})"])
        out += f"{ind}if ({cond})\n{ind}{{\n"
        ind += "  "
        closers.append(ind)
        out += f"{ind}var_v0 = {vals[i + 1]};\n"
    if scope and levels:
        out += f"{ind} do {{ if (!(arg3 & 0x80000)) {{ var_v0 = {vals[-1]}; }} }} while (0);\n"
    for c in reversed(closers):
        out += f"{c[:-2]}}}\n"
    return out


def variants(rng):
    r = rng.random()
    if r < .95:
        src = TEMPLATE % {"ret": rng.choice(["unsigned long long", "unsigned long long", "s32", "u64", "long long", "int"]),
                          "type": rng.choice(["s32", "s32", "u16", "unsigned int", "int", "u8"]),
                          "ladder": ladder(rng, rng.choice([1, 2, 3, 3, 4]), rng.random() < .5),
                          "tail": rng.choice(["  return 0;\n", "  return 0;\n", "  return 1;\n", ""])}
    else:
        src = common.c_text(rng, 12)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, "setup" if rng.random() < .97 else "other"]


FUNCTIONS = {"ladder_result_narrow.variants": variants}
