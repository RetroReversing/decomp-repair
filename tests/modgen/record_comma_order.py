"""Generators for record_comma_order (tests/module_diff.py): the module's test source mutated by text edits that open and close each
refusal (escapes, volatile, unions, bitfields, other stores, field names), plus random guard shapes."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("record_comma_order")["SOURCE"]
EDITS = [("    if (", "    use(&cfg);\n    if ("), ("    if (", "    capture(cfg);\n    if ("), ("    if (", '    __asm__("");\n    if ('),
         ("s16 a;", "volatile s16 a;"), ("struct {", "static struct {"), ("struct {", "volatile struct {"), ("s16 a;", "s16 a:4;"),
         ("struct {", "union {"), ("    if (", "    union { s16 a; u8 b; } cfg;\n    if ("), ("    if (", "    Alias cfg;\n    if ("),
         ("cfg.a = (s16) (*(u8 *)p)", "cfg.b = (s16) (*(u8 *)p)"), ("cfg.b = 0", "cfg.b = 0x1fU"), ("cfg.a = (s16)", "cfg.a = (u8)"),
         ("cfg.a = (s16) (*(u8 *)p)", "cfg.a = ready()"), ("cfg.a = (s16) (*(u8 *)p)", "cfg.a = (*(u8 *)p)"), ("cfg.a = (s16) (*(u8 *)p)", "cfg.a = cfg.b"),
         ("ready()", "ready() , 1"), ("ready())", "ready()) , x"), ("(*(u8 *)p), ready()", "(*(u8 *)p) + 1, ready()"), ("u8 b;", "u8 b; s16 a;"),
         ("u8 b;", "u8 c;"), ("{ s16 a; u8 b; } cfg;", "{ s16 a; u8 b; } cfg, other;"), ("    struct", "    cfg.b = 1;\n    struct"),
         ("    if (", "    cfg.a = 2;\n    if ("), ("    if (", "    x = cfg.a;\n    if ("), ("    struct", "    int q;\n    struct"), ("    struct", "    #define X\n    struct"),
         ("cfg.b = 0", "cfg.b = 0, cfg.a = 3"), ("(cfg.b", "(x = 1, cfg.b"), ("if (", "while ("), ("(s16)", "(int)"), ("(s16) (*(u8 *)p)", "(s16) ((*(u8 *)p) + 1)"),
         ("    struct { s16 a; u8 b; } cfg;\n", "    int x;\n    struct { s16 a; u8 b; } cfg;\n    struct { s16 a; u8 b; } cfg;\n"),
         ("    struct { s16 a; u8 b; } cfg;\n", "")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 1, 2, 3)), rng.choice(["f"] * 14 + ["nope"])]


FUNCTIONS = {"record_comma_order.variants": args}
