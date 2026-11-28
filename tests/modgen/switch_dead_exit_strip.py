"""Generators for switch_dead_exit_strip: switch arms with `if (x) { break; } else { break; }` and `do { break; } while (0);`."""
from . import common

NAMES = ["f", "func_80001234", "foo"]
IFS = ["if (a || b) { break; } else { break; }", "if (a)\n{ break; }\nelse\n{ break; }", "if (g(a)) { break; } else { break; }",
       "if (a) { break; } else { return; }", "if (a) { break; }", "if (x == (1 + 2)) { break; } else { break; }", "if ((a)) {break;} else {break;}",
       "if (a) { break; } elsewhere { break; }", "if (a) { break; } else { break; } else"]
DOS = ["do { break; } while (0);", "do {break;} while(0);", "do { break; } while (1);", "do { continue; } while (0);"]


def arm(rng):
    out = []
    for _ in range(rng.randint(0, 3)):
        k = rng.random()
        if k < .35:
            out.append(rng.choice(IFS))
        elif k < .6:
            out.append(rng.choice(DOS))
        elif k < .7:
            out.append(rng.choice(["case 1:", "case 2:", "default:", "default :", "case X:", "casey:"]))
        elif k < .75:
            out.append(rng.choice(["/* if (a) { break; } else { break; } */", "// do { break; } while (0);", '"do { break; } while (0);"']))
        else:
            out.append(common.c_text(rng, 4))
    return out


def source(rng, name):
    lines = []
    for _ in range(rng.randint(1, 3)):
        lines.append(rng.choice(["case 0:", "default:", "case 5:"]))
        lines += arm(rng)
    pre = rng.choice(["", "#if 0\n#endif\n"]) if rng.random() < .1 else ""
    inner = "\n        ".join(lines)
    return f"{pre}void {name}(s32 a) {{\n    switch (a) {{\n        {inner}\n    }}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .94 else "other"), name]


FUNCTIONS = {"switch_dead_exit_strip.variants": args}
