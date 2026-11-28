"""Generators for list_search_while (tests/module_diff.py): m2c's goto list walks, whole and damaged."""
import random
from . import common

NAMES = ["p", "cur", "node", "temp_v0"]
NEXTS = ["next", "nxt", "temp_a1"]
LABELS = ["loop_95", "loop_3", "block_9"]
LINKS = ["p->link", "*(void **)p", "p->next", "M2C_FIELD(p, void **, 0)"]
TARGETS = ["target", "gTarget", "D_80001000", "NULL", "obj->x"]
BODIES = ["p->link = next->link;", "unlink(p, next);", "p->link = next->link;\n        count--;", "", "x = 1;\n        if (x) {\n            y = 2;\n        }",
          "break;", "continue;", "goto {label};", "    deep = 1;", "z = {label_like};"]


def walk(rng, indent="    ", label=None, p=None, n=None, break_ok=True):
    p, n = p or rng.choice(NAMES), n or rng.choice(NEXTS)
    label = label or rng.choice(LABELS)
    link = rng.choice(LINKS).replace("p", p) if rng.random() < .5 else f"{p}->link"
    target = rng.choice(TARGETS)
    body = rng.choice(BODIES).replace("{label}", label).replace("{label_like}", label + "x")
    if rng.random() < .8:
        body = body.replace("p->link", f"{p}->link").replace("next", n)
    i = indent
    text = (f"{i}if ({p} != NULL) {{\n{label}:\n{i}    {n} = {link};\n{i}    if ({n} != {target}) {{\n{i}        {p} = {n};\n{i}        if ({p} != NULL) {{\n"
            f"{i}            goto {label};\n{i}        }}\n{i}    }} else {{\n{i}        {body}\n{i}    }}\n{i}}}\n")
    r = rng.random()
    if r < .08:
        text = text.replace("goto", "goto ", 1).replace(f"goto {label}", f"goto {label}x", 1)
    elif r < .12:
        text = text[:-3]  # unclosed
    elif r < .16:
        text = text.rstrip("\n") + "\n" + i + "}\n"
    elif r < .2:
        text = text.replace("    } else {", "    } else if (a) {", 1)
    elif r < .24:
        text = text.replace("{\n" + i + "    }\n" + i + "}", "{\n" + i + "    } extra();\n" + i + "}", 1) if rng.random() < .5 else text.replace("}\n" + i + "}\n", "}\n" + i + "  y = 1;\n" + i + "}\n")
    return text


def source(rng):
    parts = [f"void f(void) {{\n    {rng.choice(NAMES)} = head;"]
    for k in range(rng.randint(0, 3)):
        parts.append(walk(rng, rng.choice(["    ", "    ", "        ", ""]), label=rng.choice(LABELS) if rng.random() < .5 else LABELS[k % 3]))
        if rng.random() < .3:
            parts.append(rng.choice(["    goto loop_95;", "loop_95_after:", "    // loop_3", common.c_text(rng, 3)]))
    parts.append("}\n")
    return "\n".join(parts)


def variants(rng):
    return [source(rng), "f"]


FUNCTIONS = {"list_search_while.variants": variants}
