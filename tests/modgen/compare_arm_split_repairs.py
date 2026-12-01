"""Generators for compare_arm_split_repairs: the module's own test sources, mutated so each branch of both repairs fires and fails."""
from .common import mutate, test_constants

C = test_constants("compare_arm_split_repairs")
SOURCE, MASKED = C["SOURCE"], C["MASKED"]

EDITS_A = [("x == (u8)y", "x == y"), ("  if (x == (u8)y)", "  if (x == (u8)y && key)"), ("  return 0;\n}\n", "  return key;\n}\n"),
           ("u8 *row", "char *row"), ("u8 *row", "unsigned  char *row"), ("(b << 4)", "b << 4"), ("(b << 4)", "((b) << 4)"),
           ("if (b == 0xFF)", "if (b)"), ("    x = flat", "    { x = flat"), ("u8 a;", "u8 a; u8 z;"), ("key", "k2"), ("grid +", "grid+")]
EDITS_M = [("return 0;\n}", "return copy;\n}"), ("(key & 0xFF)", "key"), ("value = flat", "if (a) value = flat"),
           ("copy = id;", "copy = id; copy = id;"), ("u8 value;", "s32 value;"), ("copy;", "copy; s32 other;"),
           ("static inline", "static inline"), ("inline static", "static inline"), ("& 0xFF", "& 0xff"), ("goto", "goto"),
           ("      if (equal_byte(copy, value)) { return 1; }", "      if (equal_byte(copy, value)) { return 1; } use(copy);"),
           ("if (b == 0xFF) {", "if (b == 0xFF) { value = 1;"), ("char *base", "u8 *base"), ("f(u8 *obj)", "f(u8 *obj) /* c */"),
           ("{\n    a = obj", "{\n#define X 1\n    a = obj"), ("if (a != 0xFF)", "while (a != 0xFF)"), ("copy & 0xFF", "copy")]


def args_a(rng):
    return [mutate(rng, SOURCE, EDITS_A, (0, 0, 1, 1, 2, 3)), rng.choice(["f", "f", "f", "g"])]


def args_m(rng):
    return [mutate(rng, MASKED, EDITS_M, (0, 0, 1, 1, 2, 3)), rng.choice(["f", "f", "f", "g"])]


def args_v(rng):
    return args_m(rng) if rng.random() < .5 else args_a(rng)


FUNCTIONS = {"compare_arm_split_repairs.variants": args_v, "compare_arm_split_repairs.masked_copy_variants": args_m}
