"""Generators for row_subscript_repairs (tests/module_diff.py): scaled-index record tables, the 2-D element address and the staged byte-view row address."""

ROW = '''void f(s32 arg0) {
    s32 temp_a0;
    u8 *temp_v1;

    temp_a0 = arg0 * 0x68;
    temp_v1 = (char *)((D_800E41DC)); temp_v1 += (s32)((temp_a0));
    if (*temp_v1 != 0) {
        *temp_v1 = 0;
        M2C_FIELD((temp_a0 + D_800E41DC), s8 *, 0x61) = 1;
    }
}
'''
WIDE = 'void f(s32 i) {\n    s32 t;\n\n    t = i * 0x10;\n    M2C_FIELD((D + t), s32 *, 8) = 1;\n}\n'
MIXED = '''void f(s32 arg0, s32 arg1) {
    s32 temp_a0;
    s32 temp_a1;
    s16 *p;
    u32 *q;

    temp_a0 = arg0 * 24;
    temp_a1 = arg1 * 0x20;
    p = B + temp_a0;
    q = temp_a1 + C;
    p[2] = 5;
    *q = p[4];
    M2C_FIELD(temp_a1 + C, s32 *, 0x10) = M2C_FIELD((temp_a0 + B), s16 *, 3);
    M2C_FIELD(p, s16 *, 6) = 1;
}
'''
ADDRESS = '''extern s32 table[][4];
void f(s32 r, s32 c) {
    s32 *p;
    s32 *other;
    p = &table[r][c];
    other = &table[r + 1][c * 2];
    *p = *other;
}
'''
STAGED = '''typedef struct { u8 v; } B;
extern s32 tab[][4];
static inline u8 colof(void *q) { return ((B *) (((char *) q) + 0))->v; }
void f(void *q) {
    s32 *x;
    s32 y;
    x = &tab[((B *) (((char *) q) + 4))->v][colof(q)];
    y = tab[((B *) (((char *) q) + 4))->v][colof(q)];
}
'''
EDITS = [("0x68", "0x1"), ("0x68", "1"), ("0x68", "068"), ("0x68", "0x0"), ("temp_a0 = arg0", "temp_a0 = arg1"), ("*temp_v1 = 0;", "g(temp_v1);"), ("u8 *temp_v1;", "int temp_v1;"), ("(temp_a0 + D_800E41DC)", "(D_800E41DC + temp_a0)"),
         ("s8 *, 0x61", "s8 *, 0x062"), ("s8 *, 0x61", "s32 *, 0x61"), ("s8 *, 0x61", "unsigned short *, 0x61"), ("s8 *, 0x61", "u16 *, 0x62"), ("s8 *, 0x61", "f32 *, 0x6a"), ("0x61", "0x61 + 1"),
         ("if (*temp_v1", "if (temp_v1[0]"), ("*temp_v1 != 0", "*temp_v1 != x"), ("M2C_FIELD(", "M2C_FIELD ("), ("0x10", "17"), ("s32 *, 8", "s32 *, 7"), ("u32 *q;", "u32 *q, *r;"),
         ("p = B + temp_a0;", "p = (s16 *)(B + temp_a0);"), ("q = temp_a1 + C;", "q = (u32 *)C; q += (s32)(temp_a1);"), ("temp_a1 = arg1 * 0x20;", "temp_a1 = arg1 * 1;"), ("p[2] = 5;", "p[0x2] = 5;"),
         ("table[r][c]", "table[r][c][0]"), ("extern s32 table", "extern int table"), ("extern s32 table[][4];", "extern s32 table[][4]; extern s32 table2[3][4];"), ("s32 *p;", "int *p;"), ("table[r + 1]", "other[r]"),
         ("s32 *other;", "s32 *other, t;"), ("&table[r][c]", "&table[0][c]"), ("&table[r][c]", "&table[r][]"), ("extern s32 table[][4];", "extern s32 table[][4];\nstatic s32 table;"),
         ("(B *) (((char *) q) + 4)", "(C *) (((char *) q) + 4)"), ("colof(q)", "colof(z)"), ("colof(q)", "other(q)"), ("typedef struct { u8 v; } B;", "typedef struct { u8 v; u8 w; } B;"), ("static inline", "inline static"),
         ("static inline", "static"), ("u8 colof", "u16 colof"), ("void *q) {", "void *q, void *z) {"), ("s32 *x;", "volatile s32 *x;"), ("x = &tab", "*(B *)x = &tab"), ("y = tab", "((B *) (((char *) q) + 4))->v = tab"),
         ("extern s32 tab[][4];", "extern u32 tab[][4];"), ("extern s32 tab[][4];", "extern s32 tab[][4];\n#define Z 1"), ("void f", "int f"), ("s32 *x;", "s32 *x; s32 tab;"), ("+ 0))->v; }", "+ 0))->v; } /* c */"),
         ("(char *) q) + 0", "(char *) q) + 0x10")]


def args(rng):
    src = rng.choice([ROW, ROW, WIDE, MIXED, MIXED, ADDRESS, ADDRESS, STAGED, STAGED, STAGED])
    for _ in range(rng.choice([0, 0, 0, 1, 1, 2])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    return [src, rng.choice(["f"] * 14 + ["g"])]


FUNCTIONS = {"row_subscript_repairs.variants": args, "row_subscript_repairs.address_variants": args, "row_subscript_repairs.staged_variants": args}
