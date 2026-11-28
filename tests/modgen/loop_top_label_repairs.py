"""Generators for loop_top_label_repairs (tests/module_diff.py): `while` loops whose body opens with a load the test already made."""

TESTS = ["n->head->key != -1", "p[i] != 0", "*p != 0", "(a->next)", "list->head && list->head->key != 3", "x < 3"]
FIRSTS = ["m = n->head;", "m = p[i];", "m = *p;", "m = a->next;", "m = list->head;", "m = x;", "m == n->head;", "m = 3 + y;", "m = a ->  next ;",
          "top: m = n->head;", "  m  =  n->head ;", "m = n->head"]


PAIRS = [("n->head->key != -1", "m = n->head;"), ("p[i] != 0", "m = p[i];"), ("*p != 0", "m = *p;"), ("a->next", "m = a->next;"),
         ("list->head && list->head->key != 3", "m = list->head;"), ("n->head->key != -1", "m = n -> head ;")]


def args(rng):
    loops = []
    for _ in range(rng.randint(1, 3)):
        test = rng.choice(TESTS)
        if rng.random() < .15:
            test = test.replace("->", " -> ")
        first = rng.choice(FIRSTS)
        if rng.random() < .6:
            test, first = rng.choice(PAIRS)
        shape = rng.choice(["while ({t}) {{\n        {f}\n        k++;\n    }}"] * 4 + [ "while ({t}) {{\n{f}\n}}", "while ({t})\n        {f}",
                            "do {{\n        {f}\n    }} while ({t});", "while ({t}) {{ {f} }}", "while ({t} {{\n {f}\n}}"])
        loops.append(shape.format(t=test, f=first))
    body = "\n    ".join(loops)
    if rng.random() < .1:
        body = body.replace("m =", "/* c */ m =", 1)
    src = "int f(int *p) {\n    int m, k;\n    " + body + "\n    return m;\n}\n"
    if rng.random() < .1:
        src = "int g(void) { return 0; }\n" + src
    return [src, rng.choice(["f"] * 9 + ["g", "h"])]


FUNCTIONS = {"loop_top_label_repairs.variants": args}
