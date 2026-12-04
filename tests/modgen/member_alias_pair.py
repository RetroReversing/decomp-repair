"""Generators for member_alias_pair (tests/module_diff.py): the module's own sources (raw-offset stores, member stores) mutated."""
from modgen.common import mutate, test_constants

C = test_constants("member_alias_pair")
SOURCE, MEMBER = C["SOURCE"], C["MEMBER_SOURCE"]
EDITS = [("+ 4)", "+ 3)"), ("+ 4)", "+ 8)"), ("+ 4)", "+ 0x8)"), ("+ 4)", "+ 4u)"), ("+ 4)", "+ 010)"), ("+ 4)", "+ 6)"),
         ("s32 *) (((char", "s16 *) (((char"), ("s32 *) (((char", "unsigned short *) (((char"), ("s32 *) (((char", "u32 *) (((char"),
         ("extern s32 D_B;", "extern s16 D_B;"), ("extern s32 D_B;", "extern unsigned   int D_B;"), ("extern s32 D_A;", "extern u32 D_A;"),
         ("void draw", "void other(void) { D_A = 0; }\nvoid draw"), ("  count = D_B;", "  func(2);\n  count = D_B;"),
         ("  count = D_B;", "  { count = D_B; }"), ("  count = D_B;", "  if (arg0) return;\n  count = D_B;"),
         ("  count = D_B;", "  count = 1;\n" * 14 + "  count = D_B;"), ("  func(arg0, count);", "  func(arg0, D_A);"),
         ("((char *) tail) + 0", "((char *) tail + 0"), ("*((s32 *) (((char *) tail) + 0)) = 1;", "*(s32 *) ((char *) tail + 0) = 1;"),
         ("D_A = D_A + 8;", "D_A = 1;"), ("extern void *D_P;", "extern void *D_P;\nextern s32 D_C;"), ("count = D_B;", "count = D_B + D_C;"),
         ("  D_A = D_A + 8;\n", "  /* D_A */\n  D_A = D_A + 8;\n"), ("draw", "drow"),
         ("gp[0].words.w1", "gp->words.w1"), ("gp[0].words.w1", "(gp[0]).words.w1"), ("mode = D_MODE;", "mode = D_MODE + D_BORDER;"),
         ("  if (D_BORDER)", "  mode = D_MODE;\n  if (D_BORDER)"), ("gp[1].words.w0 = arg0;", "x = 1;"), ("extern Gfx *D_CURSOR;", "extern volatile s32 D_BORDER2;")]


def variants(rng):
    base = rng.choice([SOURCE, SOURCE, MEMBER])
    return [mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "draw" if rng.random() < .96 else "drow"]


FUNCTIONS = {"member_alias_pair.variants": variants}
