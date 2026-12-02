"""Generators for late_pointer_load_in_store (tests/module_diff.py): a literal store through a cast address followed by a call
that dereferences a global pointer (one dereferenced pointer per statement: Python walks a set in hash order for several)."""
from modgen.common import mutate

SOURCE = '''extern char *gActor;
extern volatile long *gProbe;
extern void link(long, long, long);
extern void settle(void);

void f(void)
{
  *((f32 *) (((char *) gActor) + 0x2C)) = -3.0f;
  link(*gProbe, 0, 1);
  settle();
}
'''

EDITS = [("(((char *) gActor) + 0x2C)", "(((char *) gProbe) + 0x2C)"), ("link(*gProbe, 0, 1);", "link(*gProbe, *gProbe, 1);"), ("link(*gProbe, 0, 1);", "link((long) gProbe, 0, 1);"),
         ("-3.0f;", "gValue;"), ("-3.0f;", "0x10;"), ("-3.0f;", "- 3;"), ("-3.0f;", ".5f;"), ("-3.0f;", "2.;"), ("-3.0f;", "7u;"),
         ("link(*gProbe, 0, 1);", "if (x) { link(*gProbe, 0, 1); }"), ("link(*gProbe, 0, 1);", "return;"), ("link(*gProbe, 0, 1);", "link(gProbe[0], 0, 1);"),
         ("link(*gProbe, 0, 1);", "link(*gProbe(), 0, 1);"), ("link(*gProbe, 0, 1);", "link(*gActor, 0, 1);"), ("link(*gProbe, 0, 1);", "x = *gProbe + 1;"),
         ("link(*gProbe, 0, 1);", "link(a, (*gProbe), 1);"), ("extern volatile long *gProbe;", "extern long gProbe;"), ("extern volatile long *gProbe;", "extern long *gProbe[4];"),
         ("extern volatile long *gProbe;", "extern u8 * gProbe;"), ("extern volatile long *gProbe;", ""), ("*((f32 *)", "*((s32 *)"), ("0x2C)) = ", "0x2C)) == "),
         ("  settle();\n", ""), ("  link(", "  /* c */ link("), ("  *((f32", "  *((f32 *) (x)) = 1;\n  *((f32"), ("void f(void)", "void g(void)"),
         ("  *((f32 *) (((char *) gActor) + 0x2C)) = -3.0f;\n", "  *((f32 *) (((char *) gActor) + 0x2C)) = -3.0f;\n  *((f32 *) (gActor)) = 1.0f;\n  link(*gActor, 0, 0);\n"),
         ("  link(*gProbe, 0, 1);\n", "  link(*gProbe, 0, 1);\n  __repair_probe = 0;\n")]
HEADERS = ["", "", "extern volatile long *gProbe;\n", "extern char *gProbe;", "extern int *gActor;"]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"]), rng.choice(HEADERS)]


FUNCTIONS = {"late_pointer_load_in_store.variants": args}
