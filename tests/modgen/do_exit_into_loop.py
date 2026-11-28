"""Generators for do_exit_into_loop: `do { body } while (c); tail;` shapes."""


def args(rng):
    body = rng.choice(["index = next[index];", "index = next[index];", "i++;", "if (x) break;", "if (x) continue;", "{ a(); }", "s = s->next; n++;"])
    cond = rng.choice(["index != start", "index != start", "n < 3", "a == b", "p->x == q", "p != 0", "x && y", "0", "1", "f(x) > 2", "u->a[1] != u->b"])
    tails = ["log_message(text);\n    index = start;", "flag = 1;", "log_message(text);", "if (x) { go(); } else { stop(); }", "if (x) { go(); } else if (y) go(); else stop();",
             "a = b;\n    b = c(1);\n    x++;", "log(1); break;", "for (i = 0; i < 3; i++) { call(i); }", "{ call(); }", ""]
    tail = rng.choice(tails)
    after = rng.choice(["done:\n    return index;", "return index;", "    case 3:\n    return 0;", "}\n", "default: x = 1;", "lab: go();"]) if rng.random() < .8 else ""
    gap = rng.choice(["", ";", "x"]) if rng.random() < .07 else ""
    two = ""
    if rng.random() < .2:
        two = f"    do {{ k++; }} while (k < 4);\n    c2();\n"
    wh = rng.choice(["while", "while", "while  ", "whil"])
    src = f"s32 f(u16 index, u16 start) {{\n    start = index;\n    do {{\n        {body}\n    }} {wh} ({cond}){gap};\n    {tail}\n{two}    {after}\n}}\n"
    if rng.random() < .05:
        src = src.replace("}\n", "", 1)
    return [src, "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"do_exit_into_loop.variants": args}
