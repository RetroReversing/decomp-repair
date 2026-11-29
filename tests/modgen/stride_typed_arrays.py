"""Generators for stride_typed_arrays (tests/module_diff.py): m2c drafts with symbols indexed by hand."""
from . import common

NAMES = ["update", "func_8000C000", "f"]

DRAFT = """/* é */
extern M2C_UNK gTotals;
extern M2C_UNK gFlags;
extern M2C_UNK gExtra;
extern M2C_UNK gColors;
extern char gChars[];
extern s32 gWords;
void update(void *self) {
    M2C_UNK *var_v0;
    s32 *temp_v1;
    s32 index;

    index = M2C_FIELD(self, u8 *, 2);
    M2C_FIELD(self, u8 *, 4) = *(u8 *)(index + &gColors);
    M2C_FIELD(self, u8 *, 5) = M2C_FIELD((index + &gColors), u8 *, 1);
    *((index * 4) + &gWords) = *(index + gChars);
    switch (index) {
    case 0:
        *((M2C_FIELD(self, u8 *, 0) * 4) + &gTotals) = 6;
        var_v0 = &gFlags;
block_1:
        *(M2C_FIELD(self, u8 *, 0) + var_v0) = 1;
        break;
    case 1:
        temp_v1 = (M2C_FIELD(self, u8 *, 0) * 4) + &gTotals;
        *temp_v1 += 0x64;
        var_v0 = &gExtra;
        goto block_1;
    }
}
"""

SMALL = [
    """extern M2C_UNK gMixed;
void update(s32 i) {
    *((i * 4) + &gMixed) = 0;
    *(i + &gMixed) = 0;
}
""",
    """extern M2C_UNK16 gH;
extern M2C_UNK gB;
void update(s32 i) {
    s32 *p;
    *((i * 2) + &gH) = 1;
    gB = 3;
    p = &gB; *(i + p) = 2;
}
""",
    """extern s32 gTotals;
void update(s32 i) {
    s32 *t;
    t = (i * 4) + &gTotals;
    *t -= 5;
    *(i + &gTotals) = (i * 010) + &gTotals;
}
""",
    """extern M2C_UNK gA;
void update(s32 i) {
    func(((i * 2) + &gA));
    func(&gA);
    *(((i + 1) * 4) + &gA) = 7;
}
""",
]

EDITS = [
    ("gTotals", "gOther"), ("* 4)", "* 2)"), ("* 4)", "* 0x4)"), ("(index + &gColors)", "(index + &gTotals)"),
    ("goto block_1;", ""), ("var_v0 = &gExtra;", "var_v0 = &gFlags;"), ("extern M2C_UNK gExtra;", "extern s32 gExtra;"),
    ("extern M2C_UNK gColors;", "extern M2C_UNK32 gColors;"), ("*temp_v1 += 0x64;", "*temp_v1 |= 0x64;"),
    ("M2C_UNK *var_v0;", "M2C_UNK *var_v0;\n    s32 other;"), ("break;", "break; "), ("index + &gColors", "index * 2 + &gColors"),
    ("*(u8 *)(index + &gColors)", "*(u8 *)(&gColors)"), ("block_1:", "block_1:  "), ("extern char gChars[];", "extern M2C_UNK gChars;"),
    ("gChars", "&gChars"), ("self) {", "self) { int u = gColors;"), ("(index * 4)", "(index * 010)"),
]


def args(rng):
    name = rng.choice(NAMES)
    r = rng.random()
    if r < 0.04:
        return [common.c_text(rng, 20), name]
    if r < 0.30:
        src = rng.choice(SMALL)
    else:
        src = common.mutate(rng, DRAFT, EDITS, rounds=(0, 0, 0, 1, 1, 2, 3))
    fn = name if rng.random() < 0.92 else "other"
    return [src.replace("update", fn), name]


FUNCTIONS = {"stride_typed_arrays.variants": args}
