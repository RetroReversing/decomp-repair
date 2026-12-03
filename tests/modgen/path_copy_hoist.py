"""Generators for path_copy_hoist: the module test's goto-into-copy tree, plus plain if/else trees with the same copy on every path, edited."""
from . import common

K = common.test_constants("path_copy_hoist")
SOURCE = K["SOURCE"]
PLAIN = '''void f(Obj *obj, s32 a, s32 b) {
    Obj *cursor;
    s32 mode;

    mode = a;
    if (a == 1) {
        cursor = obj;
        start(obj);
    } else if (a == 2) {
        cursor = obj;
        if (b) {
            mode = 3;
            cursor = obj;
        }
    } else {
        cursor = obj;
        mode = 0;
    }
    walk(cursor, mode);
}
'''
CONST = PLAIN.replace("cursor = obj;", "count = 3;").replace("Obj *cursor;", "s32 count;").replace("walk(cursor", "walk(count")
LOOPED = '''void f(Obj *obj) {
    Obj *cursor;

top:
    if (obj->kind == 1) {
        cursor = obj;
        obj = obj->next;
        if (obj) {
            goto top;
        }
    } else {
        cursor = obj;
    }
    walk(cursor);
}
'''
EDITS = [
    ("cursor = obj;", "cursor = obj + 1;"), ("cursor = obj;", "cursor = 0;"), ("cursor = obj;", "cursor = &obj;"), ("Obj *cursor;", "Obj *cursor, *other;"), ("Obj *cursor;", "volatile Obj *cursor;"),
    ("walk(cursor", "walk(&cursor"), ("start(obj);", "obj = 0;"), ("start(obj);", "return;"), ("start(obj);", "obj++;"), ("mode = 3;", "obj = 0;"), ("if (a == 1) {", "if (cursor == 0) {"),
    ("} else {\n        cursor = obj;\n        mode = 0;", "} else {\n        mode = 0;"), ("} else if (a == 2) {", "} else if (b) {"), ("a == 2", "a == 2 && cursor"),
    ("else if (a == 2)", "else"), ("    mode = a;\n", ""), ("goto block_9;", "return;"), ("goto block_9;", "goto block_10;"), ("block_9:\n", ""), ("A = 0;", "obj = 0;"),
    ("kind = obj->kind;", "kind = obj->kind;\n    cursor = 0;"), ("void f", "void g"), ("{\n", "{\n    s32 pad;\n"), ("cursor = obj;", "cursor=obj ;"), ("cursor = obj;", "cursor = kind;"),
    ("count = 3;", "count = -1;"), ("count = 3;", "count = 0x10;"), ("count = 3;", "count = 3u;"), ("count = 3;", "count++;"),
]


def args(rng):
    base = rng.choice([SOURCE, PLAIN, PLAIN, CONST, LOOPED])
    src = common.mutate(rng, base, EDITS, rounds=(0, 0, 1, 1, 2))
    name = "f" if rng.random() > .05 else "missing"
    if "void g" in src:
        name = "g"
    return [src, name]


FUNCTIONS = {"path_copy_hoist.variants": args}
