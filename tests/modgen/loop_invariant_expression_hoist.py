"""Generators for loop_invariant_expression_hoist: the list walker of the module's own test, edited, and fenced statements."""
from . import common

SOURCE = common.test_constants("loop_invariant_expression_hoist")["SOURCE"]
EXPR = "(M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)"
EDITS = [(EXPR, "(M2C_FIELD(node, const u16 *, 0x216) + 0x64)"), ("M2C_FIELD(node, s16 *, 8) = (s16) (temp - 0x64);", "g(node);"),
         ("(s16) (M2C_FIELD(", "(s32) (M2C_FIELD("), ("temp == (s16)", "temp == (u16)"), ("void walk(void *arg0)", "void walk(void *arg0, int n)"),
         ("    s16 temp;\n", "    s16 temp;\n    int key;\n"), ("    s16 temp;\n    void *node;\n", "    s16 temp;\n    void *node;\n    s32 arg1 = 0;\n"),
         ("(M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)", "(arg0 + 0x64)"), ("(M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)", "(M2C_FIELD(arg0, void *, 0x216) + 0x64)"),
         ("(M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)", "(temp + 0x64)"), ("(M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)", "(M2C_FIELD(arg0, const u16 *, 0x216) + n)"),
         ("do { node = head; } while (0);", "node = head;"), ("do { node = M2C_FIELD(node, void **, 0xC); } while (0);", "node = M2C_FIELD(node, void **, 0xC);"),
         ("do { node = head; } while (0);", "do { node = head; break; } while (0);"), ("do { node = head; } while (0);", "do { s32 z; } while (0);"),
         ("    if (node != NULL) {", "    g();\n    if (node != NULL) {"), ("    if (node != NULL) {", "    M2C_FIELD(node, s8 *, 1) = 0;\n    if (node != NULL) {"),
         ("    if (node != NULL) {", "    arg0 = 0;\n    if (node != NULL) {"), ("        do {\n            temp", "        while (node) {\n            temp"),
         ("        } while (node != NULL);", "        }"), ("temp == ", "temp = "), ("temp == ", "&"), ("        do {\n            temp", "        for (;;) {\n            temp"),
         ("} while (0);\n    if", "} while (0);\n    goto z;\n    if"), ("    if (node != NULL) {", "    if (arg1) do { node = 0; } while (0);\n    if (node != NULL) {"),
         ("#define", "# define"), ("void walk", "static void walk"), ("do { node = head; } while (0);", "do { do { node = head; } while (0); } while (0);"),
         ("    if (node != NULL) {", "    else do { node = 0; } while (0);\n    if (node != NULL) {"), ("extern void *head;", "extern void *head;\nvolatile int vv;"),
         ("0x216", "0x216 + 2"), ("0x64)", "0x64) + (s16) (M2C_FIELD(arg0, const u16 *, 0x216) + 0x64)")]


def args(rng):
    src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .1:
        src = src.replace("\n", "\r\n" if rng.random() < .5 else "\n\n", 4)
    name = rng.choice(["walk"] * 12 + ["missing"])
    return [src, name]


def fences(rng):
    src, name = args(rng)
    return [src, name, rng.random() < .5]


FUNCTIONS = {"loop_invariant_expression_hoist.variants": args, "loop_invariant_expression_hoist.unwrap_fences": fences}
