"""Generators for independent_statement_swap (tests/module_diff.py): the module's own constructor mutated by text edits plus small
random functions of consecutive simple statements (local assignments, stores through casts and fields, `x++`, M2C_FIELD cells of
several widths and offsets, calls, control flow); `independent` is also run on pairs of such statements directly."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("independent_statement_swap")["SOURCE"]
EDITS = [("a = arg2 + 1;", "a++;"), ("b = a * 2;", "b = c * 2;"), ("finish(rec, a, b);", "{ a = 1; b = 2; }"), ("*arg0 = rec;", "*arg0 = rec; rec->n++;"),
         ("a = arg2 + 1;", "a = arg2 + 1; asm(\"nop\");"), ("a = arg2 + 1;", "L: a = arg2 + 1;"), ("a = arg2 + 1;", "case 1: a = 2;"), ("s32 a;", "volatile s32 a;"),
         ("a = arg2 + 1;", "#define X 1\n    a = arg2 + 1;"), ("a = arg2 + 1;", "a = arg2 + 1; /* c */"), ("*arg0 = rec;", "arg1->count--;"),
         ("*arg0 = rec;", "if (a) { a = 1; b = 2; }"), ("b = a * 2;", "b = *arg0;"), ("a = arg2 + 1;", "*arg1 = a;")]
LEFTS = ["a", "b", "c", "*p", "*q", "p->x", "p->y", "q->x", "((s32 *) p)[1]", "*((s32 *) (((char *) p) + 4))", "x.f", "arr[i]", "M2C_FIELD(p, s32 *, 0)",
         "M2C_FIELD(p, s32 *, 4)", "M2C_FIELD(p, u8 *, 3)", "M2C_FIELD(q, s32 *, 0)", "M2C_FIELD(p, f64 *, 0)", "M2C_FIELD(p, Foo *, 8)", "M2C_FIELD(p, s16 *, -2)",
         "M2C_FIELD( p , s32 * , 0x4 )", "M2C_FIELD(p, s32 **, 0)", "M2C_FIELD(p, *, 0)", "M2C_FIELD(p, s32 *, 04)", "M2C_FIELD(p, s32 *, 00)"]
RIGHTS = ["a", "b + 1", "1", "*p", "p->x", "q->y + a", "foo(a)", "inline_fn(a)", "M2C_FIELD(q, s32 *, 0)", "M2C_FIELD(p, s32 *, 4) + 1", "(a ? b : c)", "arr[b]",
          "__repair_rec_60_s32 * 2", "c == 2", "-a", "a << 2"]
OPS = ["=", "=", "=", "+=", "-=", "|=", "<<=", ">>="]
STEPS = ["a++;", "b--;", "p->count++;", "*p++;", "q->n--;", "x = a++ + b;", "i ++ ;", "M2C_FIELD(p, s32 *, 0)++;"]


def statement(rng):
    k = rng.random()
    if k < .8:
        return f"{rng.choice(LEFTS)} {rng.choice(OPS)} {rng.choice(RIGHTS)};"
    if k < .9:
        return rng.choice(STEPS)
    return rng.choice(["foo(a);", "if (a) b = 1;", "L: a = 1;", "{ a = 1; }", "return;", "a == b;", "s32 t = 1;", "break;", "while (a) { b = 1; }"])


def small(rng):
    n = rng.randint(2, 6)
    lines = ["    " + statement(rng) for _ in range(n)]
    if rng.random() < .15:
        lines.insert(rng.randint(0, n), "    if (a) {\n        " + statement(rng) + "\n        " + statement(rng) + "\n    }")
    if rng.random() < .03:
        lines.insert(0, '    asm("nop");')
    if rng.random() < .03:
        lines.insert(0, "#if 1")
    if rng.random() < .05:
        lines.insert(rng.randint(0, len(lines)), "    /* gap */")
    return "void f(s32 a, s32 b, s32 c, s32 *p, s32 *q) {\n" + "\n".join(lines) + "\n}\n"


def args(rng):
    if rng.random() < .25:
        return [mutate(rng, SOURCE, EDITS, rounds=(0, 1, 1, 2, 3)), rng.choice(["make"] * 14 + ["nope"])]
    return [small(rng), rng.choice(["f"] * 25 + ["nope"])]


def pair(rng):
    return [statement(rng), statement(rng)]


FUNCTIONS = {"independent_statement_swap.variants": args, "independent_statement_swap.independent": pair}
