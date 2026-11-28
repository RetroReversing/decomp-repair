"""Generators for arm_index_offsets (tests/module_diff.py): switches whose arms read slots of tables."""
from . import common

NAMES = ["f", "func_80001000", "panel"]


def arm(rng, value, base, step, kinds, jitter):
    off = lambda b: hex(b + (step * value if not jitter else rng.choice([0, 4])))
    parts = []
    for k in kinds:
        if k == 0:
            parts.append(f"(*(void **)((char *)ent + {off(base)}))")
        elif k == 1:
            parts.append(f"(char *)ent + {off(base + 0x20)}")
        elif k == 2:
            parts.append(f"M2C_FIELD(ent, {rng.choice(['void *', 'u8 *', 's32 (*)(int)'])}, {off(base + 0x40).upper().replace('0X', '0x')})")
        else:
            parts.append(f"tbl + {off(base + 0x60)}")
    return f"use({', '.join(parts)});"


def source(rng, name):
    var = rng.choice(["j", "idx", "k"])
    step = rng.choice([4, 4, 8, 0x10, 0x20])
    base = rng.choice([0x418, 0x20, 0x100, 0x30])
    kinds = [rng.choice([0, 1, 2, 3]) for _ in range(rng.randint(1, 3))]
    values = rng.sample(range(0, 8), rng.randint(2, 5))
    if rng.random() < .3:
        values.sort()
    jitter = rng.random() < .15
    arms = []
    for v in values:
        label = rng.choice([f"case {v}:", f"case {v}:", f"case {v:#x}:", f"case {v:#X}:"]) if rng.random() < .995 else "case 012:"
        extra = rng.choice(["", "", f" {var}++;", f" {var} = 3;", f" {var} += 1;", f" {var} == 2;"]) if rng.random() < .15 else ""
        arms.append(f"    {label}\n      {arm(rng, v, base, step, kinds, jitter)}{extra}\n      break;")
    if rng.random() < .3:
        arms.insert(rng.randint(0, len(arms)), "    default:\n      break;")
    inner = ""
    if rng.random() < .15:
        inner = f"    case 9:\n      switch ({var}) {{\n        case 0: x = ent + 0x100;\n        case 1: x = ent + 0x108;\n        case 2: x = ent + 0x110;\n      }}\n      break;\n"
    body = "\n".join(arms)
    sw = f"  switch ({var}) {{\n{body}\n{inner}  }}"
    if rng.random() < .1:
        sw = sw.replace("{", "{ /* case 4: */ ", 1)
    return f"void {name}(void) {{\n  for ({var} = 0; {var} < 6; {var}++) {{\n  {sw}\n  }}\n}}\n"


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else "zz"), name]


FUNCTIONS = {"arm_index_offsets.variants": variants}
