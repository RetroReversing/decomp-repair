"""Generators for float_arm_roles (tests/module_diff.py): the docstring's if/else that stores one float field in both arms."""
from modgen.common import mutate

UPDATE = """void fn(Obj *obj, f32 c, f32 limit, f32 y, f32 scale) {
    f32 r;
    f32 v;
    if (c) {
        r = (limit - y) * 30.0f;
        v = obj->speed;
        r = (f32)((f64)(r - v) * K + (f64)v);
    } else {
        r = scale * 14.999999f;
    }
    obj->speed = r;
}
"""

SHARED = """void fn(Obj *obj, f32 c, f32 q, f32 z) {
    f32 t;
    if (c) {
        t = obj->a;
        obj->x = t + 1.0f;
    } else {
        obj->x = q * 2.0f;
    }
}
"""

UPDATE_EDITS = [
    ("(f32)((f64)(r - v) * K + (f64)v)", "r + v"), ("(f32)((f64)(r - v) * K + (f64)v)", "(f64)v + (f64)(r - v) * K"), ("(f32)((f64)(r - v) * K + (f64)v)", "(f32)(v + r)"),
    ("(f32)((f64)(r - v) * K + (f64)v)", "(f32)((r - v) * K + v)"), ("(f32)((f64)(r - v) * K + (f64)v)", "(f32)((f64)(r - v) * K + v)"),
    ("v = obj->speed;", "v = obj->speed;\n        v2 = 1;"), ("v = obj->speed;", "v = obj->other;"), ("    f32 v;\n", "    f32 v;\n    f32 v2;\n"),
    ("r = scale * 14.999999f;", "r = scale;"), ("r = scale * 14.999999f;", "r = f(scale);"), ("    f32 r;\n", ""), ("obj->speed = r;", "obj->speed = r + 1.0f;"),
    ("obj->speed = r;", "f(obj)->speed = r;"), ("obj->speed = r;", "obj->speed = r;\n    use(v);"), ("} else {", "} else if (d) {\n        r = 3.0f;\n    } else {"),
    ("    f32 v;\n", "    f32 v, w;\n"), ("(limit - y) * 30.0f;", "(limit - y) * 30.0f; use(r);"), ("asm", "asm"), ("f32 r;", "volatile f32 r;"),
    ("v = obj->speed;", "v = obj->speed;\n        w = v;"), ("obj->speed = r;", "obj->speed[0] = r;"),
]

SHARED_EDITS = [
    ("t = obj->a;", "t = f(obj);"), ("t = obj->a;", "t = 1.0f;"), ("obj->x = t + 1.0f;", "obj->x = t;"), ("obj->x = t + 1.0f;", "obj->x += t;"),
    ("obj->x = q * 2.0f;", "obj->x = q + 2.0f;"), ("obj->x = q * 2.0f;", "obj->x = q;"), ("obj->x = q * 2.0f;", "obj->x = f(q) * 2.0f;"),
    ("obj->x = q * 2.0f;", "obj->x = obj->b * 2.0f;"), ("obj->x = q * 2.0f;", "obj->x = (q + z) * 2.0f;"), ("obj->x = q * 2.0f;", "obj->y = q * 2.0f;"),
    ("obj->x = q * 2.0f;", "obj->x = t * 2.0f;"), ("    f32 t;\n", ""), ("    f32 t;\n", "    f32 t;\n    t = 0.0f;\n"), ("f32 q", "s32 q"), ("f32 q, f32 z", "f32 z"),
    ("        t = obj->a;\n", "        t = obj->a;\n        w = 1;\n"), ("obj->x", "r"), ("} else {", "} else if (d) {\n        obj->x = 1.0f;\n    } else {"),
    ("obj->a", "arr[i]"), ("obj->x = t + 1.0f;", "obj->x = t + obj->a;"), ("f32 c,", "f32 c, f32 obj2,"), ("q * 2.0f", "obj->a * 2.0f"),
]


def args(rng):
    if rng.random() < .45:
        src = mutate(rng, UPDATE, UPDATE_EDITS, rounds=(0, 0, 1, 1, 2))
    else:
        src = mutate(rng, SHARED, SHARED_EDITS, rounds=(0, 0, 1, 1, 2))
    header = rng.choice(["", "", "typedef struct { f32 a; f32 b; f32 speed, x; } Obj;\n", "f32 q;\n", "f32 arr[4];\n"])
    return [src, rng.choice(["fn"] * 25 + ["nope"]), header]


FUNCTIONS = {"float_arm_roles.variants": args}
