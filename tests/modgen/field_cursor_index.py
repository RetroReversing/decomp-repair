"""Generators for field_cursor_index (tests/module_diff.py): `do { ... q += 4; } while (i < N)` walks over a member array, typed or M2C_FIELD."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate, test_constants

TYPED = '''typedef struct Node {
    s32 a;
    struct Node *next;
    f32 cost;
    struct Node *nbr[16];
} Node;
extern s32 total;
void visit(Node *);

void f(Node *cur) {
    u32 i;
    i = 0;
    {
        char *q = (char *) cur;
        do {
            Node *nb = ((volatile Node *) q)->nbr[0];
            i++;
            if (nb != NULL && nb->cost == -1.0f) {
                if (total) {
                    visit(((volatile Node *) q)->nbr[0]);
                } else {
                    visit(((volatile Node *) q)->nbr[0]);
                }
            }
            q += sizeof(Node *);
        } while (i < 16);
    }
}
'''

M2C = '''extern void *D;
void visit(void *);

void f(void *var_s1) {
    u32 var_s2;
    void *var_s0;
    void *temp;

    var_s2 = 0;
    var_s0 = var_s1;
    do {
        temp = M2C_FIELD(var_s0, void **, 0x14);
        var_s2 += 1;
        if (temp != NULL) {
            visit(M2C_FIELD(var_s0, void **, 0x14));
        }
        var_s0 += 4;
    } while (var_s2 < 0x10U);
}
'''

EDITS_TYPED = [("nbr[16]", "nbr[8]"), ("(i < 16)", "(i < 8)"), ("(i < 16)", "(i < 010)"), ("(i < 16)", "(i < 17)"), ("i++;", "i += 1;"), ("i++;", "++i;"),
               ("i++;", "i = i + 1;"), ("i = 0;", "i = 1;"), ("i = 0;", ""), ("sizeof(Node *)", "4"), ("sizeof(Node *)", "8"), ("sizeof(Node *)", "010"),
               ("q += sizeof(Node *);", "q += sizeof(Node *);\n            i++;"), ("char *q = (char *) cur;", "char *q;\n        q = cur;"),
               ("char *q = (char *) cur;", "q = cur;"), ("(volatile Node *)", "(Node *)"), ("visit(((volatile Node *) q)->nbr[0]);", "visit(q);"),
               ("do {", "do {\n            continue;"), ("} while (i < 16);", "} while (i < 16);\n        use(q);"), ("struct Node *nbr[16];", "u8 nbr[16];"),
               ("s32 a;", "s32 nbr[3];"), ("Node *nb", "Node *cur"), ("typedef struct Node {", "struct Node {"), ("} Node;", "};"),
               ("u32 i;", "u32 i;\n    Node *q;"), ("f32 cost;", "s16 cost;"), ("while (i < 16)", "while (i < (16))"), ("while (i < 16)", "while (i < 16U)"),
               ("cur", "base"), ("[0]", "[1]"), ("i = 0;", "i = 0;\n    i = 0;"), ("    i = 0;\n", "    if (total) {\n    i = 0;\n    }\n")]
EDITS_M2C = [("0x10U", "0x8U"), ("0x10U", "010"), ("0x10U", "0"), ("0x14", "0x18"), ("var_s0 += 4;", "var_s0 += 8;"), ("var_s0 += 4;", "var_s0 += 0x4;"),
             ("var_s0 += 4;", "var_s0 += sizeof(void *);"), ("var_s2 += 1;", "var_s2++;"), ("var_s2 += 1;", "var_s2 += 2;"), ("var_s2 = 0;", ""),
             ("var_s2 = 0;", "var_s2 = 1;"), ("void **", "s32 *"), ("var_s0 = var_s1;", "var_s0 = (void *) var_s1;"), ("var_s0 = var_s1;", "var_s0 = var_s0;"),
             ("do {", "do {\n        break;"), ("var_s2 += 1;", "var_s2 += 1;\n        var_s2 += 1;"), ("visit(M2C_FIELD(var_s0, void **, 0x14));", "visit(var_s0);"),
             ("var_s0 += 4;", "var_s1 += 1;\n        var_s0 += 4;"), ("var_s2 < 0x10U", "var_s2 < (0x10U)"), ("void *var_s0;\n", ""), ("void *var_s0;", "u8 *var_s0;")]


def source(rng):
    t = rng.random()
    if t < .55:
        src, edits = TYPED, EDITS_TYPED
    elif t < .9:
        src, edits = M2C, EDITS_M2C
    else:
        return rng.choice([TYPED, M2C]).replace("f(", "g(", 1)
    src = mutate(rng, src, edits, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .15:
        src = src.replace("void visit(", "void visit2(", 1)
    return src


def args(rng):
    src = source(rng)
    header = rng.choice(["", "", "", "extern s32 total;\n", TYPED.split("extern s32 total;")[0]])
    return [src, "f" if rng.random() < .95 else "g", header]


FUNCTIONS = {"field_cursor_index.variants": args}
