"""Generators for initialized_local_merge (tests/module_diff.py)."""
DECLS = ["s32 state = obj->state;", "u16 h = start(state, cam->x);", "Cam *cam = &cams[obj->id];", "s32 i;", "u16 h2;",
         "u16 k = 1;", "u16 m = 2;", "s32 a = f(1, 2);", "s32 b = g(x), c;", "u8 *p = buf;", "unsigned int z = 0;",
         "struct Foo *q = NULL;", "return 0;"]
BODY = ["stop(h);", "h2 = start(i, cam->x);", "stop(h2);", "use(k);", "k = g();", "use(k);", "use(m);", "m = g();",
        "use(a);", "a = 3;", "use(a);"]


def args(rng):
    def block(depth):
        out = []
        pad = "    " * depth
        for _ in range(rng.randint(0, 4)):
            out.append(pad + rng.choice(DECLS))
        if rng.random() < .3:
            out.append("")
        for _ in range(rng.randint(0, 5)):
            out.append(pad + rng.choice(BODY))
        if depth < 3 and rng.random() < .6:
            out.append(pad + rng.choice(["if (state == 1) {", "for (i = 0; i < 3; i++) {", "while (x) {"]))
            out += block(depth + 1)
            out.append(pad + "}")
        return out
    src = "void f(Obj *obj)\n{\n" + "\n".join(block(1)) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("{", "{ // c", 1)
    return [src, rng.choice(["f"] * 15 + ["nope"])]


FUNCTIONS = {"initialized_local_merge.variants": args, "initialized_local_merge.split": args}
