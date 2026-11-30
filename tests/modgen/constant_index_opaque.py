"""Generators for constant_index_opaque (tests/module_diff.py): a function with a constant-index local or a literal index repeated in a table."""

LITERAL = '''void f(u32 arg0)
{
    if (G[arg0].flag == 0) {
        D[2].a = 0;
        D[2].b = 0;
        D[2].c = 0;
        G[arg0].flag = 1;
    }
}
'''
LOCAL = 'void f(int a)\n{\n    int i;\n    i = 2;\n    D[i].a = 0;\n}\n'
OTHER = ['int f(int a)\n{\n    int i;\n    i = 2;\n    return i + a;\n}\n',
         'void f(int a)\n{\n    int x[3];\n    int y[3];\n    int z[3];\n    D[3].a = a;\n}\n',
         'void f(int a, int b)\n{\n    int i;\n    int j;\n    i = 0x10;\n    j = 3;\n    T[i] = a;\n    T[j] = b;\n    U[j] = i;\n    V[0x10] = 1;\n    V[0x10] = 2;\n    V[0x10] = 3;\n    V[0x10] = 4;\n}\n',
         'void f(void)\n{\n    D[2] = 1;\n    D[2] = 2;\n    D[2] = 3;\n}\n',
         'void f(int *p, char c)\n{\n\tint k;\n\tk = 4;\n\tp[k] = 1;\n\tp[7] = 2;\n\tp[7] = 3;\n\tp[7] = 4;\n\tp[7] = 5;\n}\n']
EDITS = [("u32 arg0", "void"), ("u32 arg0", "u32 *arg0"), ("D[2]", "D[3]"), ("D[2].b", "D[0x2].b"), ("D[2].c", "D[02].c"), ("int i;", "int i, j;"),
         ("i = 2;", "i = 0;"), ("i = 2;", "i == 2;"), ("D[i]", "D[i + 1]"), ("void f", "int f"), ("f(", "g("), ("    i = 2;", "x: i = 2;"),
         ("G[arg0]", "G[1]"), ("    ", "\t")]


def args(rng):
    src = rng.choice([LITERAL, LITERAL, LOCAL, LOCAL] + OTHER)
    for _ in range(rng.choice([0, 0, 1, 1, 2])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    if rng.random() < .1:
        src += LOCAL.replace("f(", "h(")
    return [src, rng.choice(["f"] * 12 + ["h", "g"]), rng.choice(["", "", "", "int unused_choice;", "int record_index;"])]


FUNCTIONS = {"constant_index_opaque.variants": args}
