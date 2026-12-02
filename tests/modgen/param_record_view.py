"""Generators for param_record_view (tests/module_diff.py): m2c byte-offset reads of a `void *` parameter or local."""
from modgen.common import mutate

SOURCE = '''extern s32 D_80100000;
void helper(void *);

void f(void *arg0, s32 arg1) {
    D_80100000 = arg1;
    if ((*((u16 *) (((char *) arg0) + 4))) != 0) {
        *((s16 *) (((char *) arg0) + 0x18)) = (s16) (*((volatile u32 *) (((char *) arg0) + 0x34)));
    }
    *((f64 *) (((char *) arg0) + 8)) = 0.0;
    helper(arg0);
}
'''

LOCAL = '''void g(u16 *tab, s32 n) {
    void *cmd;
    cmd = ((char *) tab) + (n * 0x50 + 0x10);
    lookup(cmd + 0x30, n);
    *((s32 *) (((char *) cmd) + 0x30)) = 0;
    *((s32 *) (((char *) cmd) + 0x40)) = n;
    *((s16 *) (((char *) cmd) + 0x40)) = 1;
    *((s16 *) (((char *) cmd) + 0x42)) = 2;
    *((u8 *) (((char *) cmd) + 0x3F)) = 3;
}
'''

EDITS = [("+ 8)", "+ 6)"), ("+ 8)", "+ 010)"), ("+ 4)", "+ 0x34)"), ("+ 0x18)", "+ 0x36)"), ("helper(arg0);", "helper((char *) arg0 + 4);"),
         ("helper(arg0);", "arg0 = 0;"), ("helper(arg0);", "helper(arg0, arg0);"), ("void *arg0, s32 arg1", "void *arg0, void *arg1"),
         ("(*((u16 *)", "(*((s16 *)"), ("0.0;", "0.0; *((u32 *) (((char *) arg0) + 8)) = 0;"), ("(s16) (*((volatile u32", "(s16) (*((u32"),
         ("void f(", "void f (void *a0, "), ("s32 arg1", "s32 arg1, void *arg2"), ("helper(arg0);", "helper(arg0); *((u8 *) (((char *) arg2) + 1)) = 1;"),
         ("f(void", "f(const void"), ("0x34", "0x35"), ("D_80100000 = arg1;", "D_80100000 = arg1; arg0[1] = 2;"), ("(char *)", "(char*)"),
         ("*((f64 *)", "*((f32 *)"), ("helper(arg0);\n}", "}\n"), ("void helper(void *);\n", "void helper(void *);\ntypedef struct Rec_f_arg0 Rec_f_arg0;\n")]
LEDITS = [("lookup(cmd + 0x30, n);", "lookup(cmd[1], n);"), ("+ 0x42)", "+ 0x44)"), ("+ 0x42)", "+ 0x41)"), ("*((s16 *) (((char *) cmd) + 0x42)) = 2;", ""),
          ("*((s32 *) (((char *) cmd) + 0x40)) = n;", ""), ("cmd + 0x30", "cmd + 0x40"), ("cmd + 0x30", "cmd + 0x42"), ("cmd + 0x30", "cmd + 5"),
          ("cmd = ((char", "cmd = ((u8"), ("    cmd = ", "    cmd = cmd + 4;\n    cmd = "), ("void *cmd;", "void *cmd, *other;"), ("void *cmd;", "void *cmd;\n    void *q;"),
          ("n;\n    *((s16", "n;\n    *((volatile s16"), ("0x3F", "0x041"), ("lookup(", "lookup(cmd, "), ("0x40)) = 1", "0x040)) = 1"),
          ("g(u16", "h(u16"), ("0x30)) = 0", "0x30)) = 0.0"), ("*((s32 *) (((char *) cmd) + 0x30)) = 0;", "*((f64 *) (((char *) cmd) + 0x30)) = 0;"),
          ("    cmd = ((char *) tab)", "    if (n) cmd = ((char *) tab)")]


def args(rng):
    if rng.random() < .55:
        src = mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2))
        name = "f"
    else:
        src = mutate(rng, LOCAL, LEDITS, (0, 0, 1, 1, 2))
        name = "g"
    return [src, name if rng.random() < .95 else "nope"]


FUNCTIONS = {"param_record_view.variants": args}
