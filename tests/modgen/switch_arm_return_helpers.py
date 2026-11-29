"""Generators for switch_arm_return_helpers (tests/module_diff.py): dispatcher switches whose arms call and return, with locals shared or lent."""
from . import common


def arm(rng, k, kind):
    ret = "return;" if kind == "void" else f"return {rng.choice(['0', '1', 'a', 'x'])};"
    shape = rng.random()
    if shape < .5:
        body = f"        {rng.choice(['g(a);', 'h(x, a);', 'start(gQueue);', 'x = k(a);'])}\n        {ret}"
    elif shape < .65:
        body = f"        pad = msg->data;\n        {rng.choice(['read(pad);', 'send(pad, a);'])}\n        {ret}"
    elif shape < .75:
        body = f"        {{\n        char *q;\n        if (gLocked != 0) {{\n            {ret}\n        }}\n        q = gQueue;\n        receive(q, 0);\n        {ret}\n        }}"
    elif shape < .82:
        body = f"        g(a);\n        break;"
    elif shape < .88:
        body = f"        {rng.choice(['x = a;', 'y = 2;'])}\n        g(x);\n        {ret}"
    elif shape < .93:
        body = f"        {rng.choice(['h(&x);', 'p = &y;'])}\n        g(a);\n        {ret}"
    else:
        body = f"        lbl: g(a);\n        {ret}"
    return f"    case {k}:\n{body}\n"


def args(rng):
    kind = rng.choice(["int", "int", "void", "static int", "s32 *"])
    ret_default = "" if kind == "void" else "    return 0;\n"
    params = rng.choice(["Msg *msg, int a", "int a", "int a, int b"])
    msg = "msg->kind" if "msg" in params else "a"
    arms = "".join(arm(rng, k, kind.replace("static ", "")) for k in rng.sample(range(8), rng.randint(1, 4)))
    if rng.random() < .15:
        arms += "    default:\n        g(a);\n        return " + ("" if kind == "void" else "0") + ";\n"
    decls = "    void *pad;\n    int x;\n    int y;\n    int *p;\n"
    pre = rng.choice(["", "", "    x = a;\n", "    h(&x);\n"])
    inner = ""
    if rng.random() < .15:
        inner = "    switch (a) {\n    case 9:\n        g(a);\n        return " + ("" if kind == "void" else "1") + ";\n    }\n"
    src = f"typedef struct {{ short kind; void *data; }} Msg;\nextern char gQueue[];\nextern int gLocked;\n\n{kind} dispatch({params}) {{\n{decls}{pre}    switch ({msg}) {{\n{arms}    }}\n{inner}{ret_default}}}\n"
    name = rng.choice(["dispatch"] * 20 + ["other"])
    return [src, name]


FUNCTIONS = {"switch_arm_return_helpers.variants": args}
