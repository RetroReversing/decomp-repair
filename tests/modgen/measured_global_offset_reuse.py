"""Generators for measured_global_offset_reuse (tests/module_diff.py): m2c output folding `head = (char *)&global + N` into M2C_FIELD uses, with the judge's lui/addiu rows."""
from .common import mutate

SOURCE = '''
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
extern M2C_UNK global;
void f(void) {
    void *head;
    void *tail;
    head = (char *)&global + 0x100;
    tail = M2C_FIELD(head, void **, 4);
    if (tail == NULL) {
        M2C_FIELD(head, void **, 4) = NULL;
    }
}
'''
ROWS = [
    ['r', 'lui $v0, %hi(G)', 'lui $s2, %hi(G)'],
    ['r', 'addiu $v0, $v0, %lo(G)', 'addiu $s2, $s2, %lo(G)'],
    ['r', 'lw $s0, ($v0)', 'lw $s0, ($s2)'],
    ['r', 'move $s2, $v0', 'move $s3, $s2'],
]
ASM = ['addiu $sp, $sp, -0x28\nsw $s0, 0x18($sp)\njal cleanup\nnop\n', '', 'nop\n', 'addiu $sp, $sp, -0x18\nsw $ra, 0x14($sp)\n']
SRC_EDITS = [("void *head;", "static void *head;"), ("tail = M2C_FIELD", "use(&head); tail = M2C_FIELD"), ("if (tail == NULL) {", "if (tail == NULL) {\n        int global;"),
             ("(*(type_ptr)", "(effect(), *(type_ptr)"), ("0x100", "0x7FFFFFFF"), ("0x100", "256u"), ("head", "tail"), ("{\n    void *head;", "{\n    goto x; void *head;"),
             ("M2C_FIELD(head, void **, 4) = NULL;", "M2C_FIELD(head, void **, 4) = NULL; M2C_FIELD(head, s32 *, 0x8);"), ("    M2C_FIELD(head, void **, 4) = NULL;\n", ""),
             ("extern M2C_UNK global;", "extern int global;"), ("0x100;", "0x100; /* c */"), ("void f(void) {", "void f(void) { volatile int z;"), ("void *tail;", "void *tail; void *tail2;")]
ROW_EDITS = [(("$s2", "$s4"),), (("%lo(G)", "%lo(H)"),)]
HEADERS = ["", "", "", "", "#define head other()", "#undef M2C_FIELD", "scratch", "int global_x;", "#define M2C_FIELD(expr, type_ptr, offset) 0"]


def args(rng):
    src = mutate(rng, SOURCE, SRC_EDITS, rounds=(0, 0, 0, 1, 2))
    rows = [list(r) for r in ROWS]
    k = rng.random()
    if k < .08:
        rows = []
    elif k < .3:
        i = rng.randrange(4)
        j = rng.choice([1, 2])
        rows[i][j] = rng.choice(["nop", rows[i][j].replace("$s2", "$s5"), rows[i][j].replace("G", "H"), rows[i][j] + "  ", "lw  $s0,  ( $v0 )"])
    if rng.random() < .1:
        rows.insert(rng.randrange(len(rows) + 1), ["s", "lui $v0, %hi(0x10)", "nop"])
    return [src, "f" if rng.random() < .95 else "g", rng.choice(HEADERS), rows, rng.choice(ASM)]


FUNCTIONS = {"measured_global_offset_reuse.variants": args}
