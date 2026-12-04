"""Generators for switch_selector_inline (tests/module_diff.py): `sel = obj->kind; switch (sel)` with arms that read `sel` back."""
from modgen.common import mutate

SOURCE = '''void f(Obj *obj) {
    s32 sel;
    sel = obj->kind;
    switch (sel) {
    case 1:
        if (obj->owner == sel) {
            use(1);
        }
        break;
    case 2:
        use(2);
        break;
    default:
        break;
    }
}
'''
EDITS = [("    s32 sel;\n", "    s16 sel;\n"), ("    s32 sel;\n", "    u32 sel;\n"), ("    s32 sel;\n", "    int sel;\n"), ("    s32 sel;\n", "    unsigned int sel;\n"), ("    s32 sel;\n", "    s32 sel;\n    s32 sel;\n"),
         ("    s32 sel;\n", ""), ("sel = obj->kind;", "sel = obj->kind + 1;"), ("sel = obj->kind;", "sel = get(obj);"), ("sel = obj->kind;", "sel = obj->kind++;"), ("sel = obj->kind;", "sel = M2C_FIELD(obj, s32, 4);"),
         ("sel = obj->kind;", "sel = obj->arr[1](2);"), ("sel = obj->kind;", "sel = sel;"), ("sel = obj->kind;", "sel = obj.kind;"), ("sel = obj->kind;", "sel = obj->kind & 3;"),
         ("sel = obj->kind;", "sel = s16val;"), ("    sel = obj->kind;\n", "    if (obj) sel = obj->kind;\n"), ("    sel = obj->kind;\n", "    use(1);\n    sel = obj->kind;\n"),
         ("    sel = obj->kind;\n    switch", "    sel = obj->kind;\n    sel = 3;\n    switch"), ("    switch (sel) {", "    use(&sel);\n    switch (sel) {"),
         ("obj->owner == sel", "sel == 1"), ("obj->owner == sel", "obj->owner == other"), ("    case 2:", "    case 2:\n        use(sel);"), ("        break;\n    case 2:", "    case 2:"),
         ("        break;\n    case 2:", "        return;\n    case 2:"), ("        break;\n    case 2:", "        goto done;\n    case 2:"), ("    case 1:", "    case 0x10:"), ("    case 1:", "    case 1u:"),
         ("    case 1:", "    case -1:"), ("    case 1:", "    case A + 1:"), ("    case 1:", "    case 1: case 3:"), ("    default:\n        break;", "    default:\n        use(sel);\n        break;"),
         ("    }\n}", "    }\n    use(sel);\n}"), ("    case 2:", "    case 2: {"), ("void f", "void g"), ("    switch (sel) {", "    switch (sel) {\n    case 5:\n        use(sel);\n        break;"),
         ("sel = obj->kind;\n    switch (sel)", "sel = obj->kind; switch (sel)"), ("    s32 sel;\n", "    s32 sel;\n    u8 kind;\n")]


def args(rng):
    return [mutate(rng, SOURCE, EDITS, (0, 0, 1, 1, 2)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"switch_selector_inline.variants": args}
