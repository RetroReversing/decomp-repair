"""Generators for counter_resume_loop (tests/module_diff.py): masked-counter loops after a first loop."""
from . import common

NAMES = ["func_80001234", "foo", "bar"]
MASKS = ["0xFF", "255", "0xff", "0xFFFF", "65535", "0xFFF", "0xff"]


def loop(rng, mask):
    i, k = rng.choice(["i", "idx"]), rng.choice(["k", "j"])
    limit = rng.choice(["200", "n", "0x20", "count + 1"])
    body = rng.choice(["    arr[k] = 0;", "    arr[k] = k * 4 + k;", "    x = (k * 4) + k;", "    x = (k * 3) + k * 2;", "    if (a) continue;", "    p = &k;", "    k = 3;", "    i = 1;", ""])
    body = body.replace("k", k)
    step = f"{k} = ({k} + 1) & {mask};"
    if rng.random() < .5:
        return i, k, f"    {k} = {i} & {mask};\n    while ({k} < {limit}) {{\n{body}\n        {step}\n    }}"
    return i, k, f"    for ({k} = {i} & {mask}; {k} < {limit}; {k} = ({k} + 1) & {mask}) {{\n{body}\n    }}" if rng.random() < .8 else f"    {k} = {i} & {mask};\n    while ({k} < {limit}) {{\n{body}\n    }}"


def source(rng, name):
    mask = rng.choice(MASKS)
    i, k, lp = loop(rng, mask)
    decl = rng.choice([f"    s32 {i};", f"    int {i};", f"    unsigned int {i};", f"    u32 {i};", f"    s32 {i}, q;", ""])
    first = rng.choice([f"    for ({i} = 0; {i} < 10; {i}++) {{ x = {i} & {mask}; }}", f"    {i} = 0;\n    while ({i} < 8) {{ y = ({i} & {mask}) + 1; {i}++; }}", f"    {i} = {i} & {mask};", f"    arr[(u8) {i}] = {i}++;"])
    after = rng.choice([""] * 8 + [f"    return {k};", f"    y = {i};", f"    z = {k} + 1;"])
    pre = rng.choice(["", "/* { */\n"])
    return f"{pre}void {name}(void) {{\n    s32 {k};\n{decl}\n{first}\n{lp}\n{after}\n{rng.choice(['', '', '', '', f'    if ({k}) {{ x = 1; }}'])}\n}}\n" if rng.random() < .9 else f"void {name}(void) {{\n{decl}\n{lp}\n{after}\n{common.c_text(rng, 4)}\n}}\n"


def args(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"counter_resume_loop.variants": args}
