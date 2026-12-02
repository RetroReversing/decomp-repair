"""Generators for arm_local_into_scratch (tests/module_diff.py): a load tested, whose arm reads both the load and the scratch."""
from modgen.common import mutate

SOURCE = '''void f(u8 *rec, void *obj)
{
    s32 scratch;
    long kind;

    scratch = rec[0x80];
    use(scratch);
    kind = table[rec[1]];
    if (kind != rec[0x81]) {
        g(obj + (kind * 2));
        h(obj + (scratch * 2));
    }
    done();
}
'''

EDITS = [("    done();", "    done(scratch);"), ("        h(obj + (scratch * 2));\n", "        h(obj);\n"), ("        g(obj + (kind * 2));\n", "        g(obj);\n"),
         ("    long kind;", "    u16 kind;"), ("    long kind;", "    int kind;"), ("    long kind;", "    register long kind;"), ("    long kind;", "    unsigned long kind;"),
         ("    s32 scratch;", "    u32 scratch;"), ("    s32 scratch;", "    signed int scratch;"), ("    s32 scratch;", "    s32 scratch, other;"),
         ("    kind = table[rec[1]];", "    while (x) { }\n    kind = table[rec[1]];"), ("    kind = table[rec[1]];", "    kind = table[rec[1]] + kind;"),
         ("        h(", "        scratch = 3;\n        h("), ("        h(", "        scratch++;\n        h("), ("        h(", "        use(&scratch);\n        h("),
         ("        h(", "again:\n        h("), ("        h(", "        goto again;\n        h("), ("        h(", "        if (scratch == kind) {\n        h("),
         ("    if (kind != rec[0x81]) {", "    if (rec[0x81]) {"), ("    if (kind != rec[0x81]) {", "    if (kind == 1) {"), ("    if (kind != rec[0x81]) {", "    if (kind != rec[0x81])\n    {"),
         ("    if (kind != rec[0x81]) {\n", "    if (kind != rec[0x81]) {   \n"), ("kind * 2", "kind_x * 2"), ("    long kind;", "    long kind;\n    long other;"),
         ("        g(obj", "        {\n        long kind;\n        }\n        g(obj"), ("    done();", "    kind = 1;\n    done();"), ("        g(", "\tg("),
         ("{\n    s32", "{\n\n    s32"), ("void f(", "void g(")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"arm_local_into_scratch.variants": args}
