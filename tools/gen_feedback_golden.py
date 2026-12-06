"""Records decompdecomp's `Feedback.order` family on seeded random event sequences, for the Rust twin (src/search_feedback.rs) to match,
and writes the two tables the twin reads from the Python (src/search_feedback_tables.rs: `COMPLEMENTS`, `STRUCTURAL`).

Usage (from a decompdecomp checkout's environment, so `decompnet.app` imports):
    PYTHONPATH=<decompdecomp>/src python tools/gen_feedback_golden.py tests/golden/search/feedback.json src/search_feedback_tables.rs

Each sequence replays what the one-function deep search does with its `Feedback`: candidates are recorded with a score (None: it did not
compile), the difference rows and an output token (None: unknown; the parent's own token: the candidate changed nothing), some of them
reused from the cache, and between records the waiting queue is ordered. A few sequences are long enough to pass `HISTORY_LIMIT` (256 per
history) and `repair_diversity.LIMIT` (128 parent outputs), so the oldest-first trimming is compared too. The file holds what the Python
answered for every `order` and the final `summary`. Outputs and sources are plain names here (the Python never looks inside them)."""
import json
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import gen_rows_golden as rows_tools  # noqa: E402

from decompnet.app import repair_diversity, repair_effects, repair_selection  # noqa: E402
from decompnet.app.deep_repair_feedback import Feedback  # noqa: E402

SHORT, LONG = 120, 3
FAMILIES = sorted(set(repair_selection.COMPLEMENTS) | {f for v in repair_selection.COMPLEMENTS.values() for f in v}
                  | set(repair_diversity.STRUCTURAL) | set(repair_effects.REDIRECT))


def table_source():
    lines = ['// Written by tools/gen_feedback_golden.py from decompdecomp\'s repair_selection.COMPLEMENTS and repair_diversity.STRUCTURAL: do not edit.', '',
             'pub const STRUCTURAL: [&str; %d] = [%s];' % (len(repair_diversity.STRUCTURAL), ', '.join(json.dumps(f) for f in repair_diversity.STRUCTURAL)), '',
             'pub const COMPLEMENTS: &[(&str, &[&str])] = &[']
    for family, following in repair_selection.COMPLEMENTS.items():
        lines.append('    (%s, &[%s]),' % (json.dumps(family), ', '.join(json.dumps(f) for f in following)))
    lines.append('];')
    return '\n'.join(lines) + '\n'


def rows_pool(rng, size):
    target = [rows_tools.instruction(rng) for _ in range(rng.choice([6, 14, 20, 28, 40]))]
    other = [rows_tools.instruction(rng) for _ in range(len(target))]
    pool = []
    for _ in range(size):
        candidate = list(target if rng.random() < .85 else other)
        for _ in range(rng.randrange(0, 6)):
            k = rng.randrange(len(candidate))
            candidate[k] = rows_tools.instruction(rng)
        if rng.random() < .15 and len(candidate) > 3:
            del candidate[rng.randrange(len(candidate))]
        pool.append([list(row) for row in rows_tools.rows_of(target, candidate, rng, set('o' if rng.random() < .3 else '')) ])
    return pool


def sequence(rng, long):
    families = rng.sample(FAMILIES, rng.choice([4, 9, 16, len(FAMILIES)]))
    outputs = [f'o{i}' for i in range(400 if long else rng.choice([2, 4, 8, 30, 60]))]
    pool = rows_pool(rng, rng.choice([3, 6, 12]))
    root_score = rng.choice([40, 120, 600, 3000])
    root_output = rng.choice(outputs + [None])
    root_rows = rng.randrange(len(pool))
    feedback = Feedback('root', root_score, pool[root_rows], root_output)
    case = dict(rows=pool, root=dict(score=root_score, rows=root_rows, output=root_output), ops=[])
    names = ['root']
    counter = 0
    steps = rng.randrange(1100, 1500) if long else rng.randrange(15, 90)
    for _ in range(steps):
        if rng.random() < .3:
            queue, labels, parents = [], {}, {}
            for _ in range(rng.randrange(2, 15)):
                counter += 1
                name = f'q{counter}'
                parent = rng.choice(names) if rng.random() < .93 else 'ghost'
                queue.append(name)
                labels[name] = rng.choice(families)
                parents[name] = (parent,)
            ordered = list(queue)
            feedback.order(ordered, labels, 'root', parents)
            case['ops'].append(['order', queue, {n: [labels[n], parents[n][0]] for n in queue}, ordered])
            case['last'] = (ordered, labels, parents)
            continue
        last = case.get('last')
        if last and last[0] and rng.random() < (.25 if long else .8):
            ordered, labels, parents = last
            name = ordered[0 if rng.random() < .7 else rng.randrange(len(ordered))]
            family, parent = labels[name], parents[name][0]
        else:
            counter += 1
            name = f'r{counter}'
            family, parent = rng.choice(families), rng.choice(names)
        proof = feedback.proofs.get(parent, {})
        parent_path = list(proof.get('path', []))
        parent_score = proof.get('score')
        base = parent_score if parent_score is not None else root_score
        score = None if rng.random() < .08 else max(0, round(base * rng.choice([.4, .8, .95, 1, 1, 1.1, 1.24, 1.26, 1.6, 2])))
        output = proof.get('output') if rng.random() < .4 else rng.choice(outputs + [None]) if rng.random() < .9 else None
        rows_index = None if rng.random() < .1 else rng.randrange(len(pool))
        reused = rng.random() < .05
        feedback.record(parent, name, family, parent_path, score, pool[rows_index] if rows_index is not None else None, output, reused)
        if score is not None:
            names.append(name)
        case['ops'].append(['record', parent, name, family, parent_path, score, rows_index, output, reused])
    case.pop('last', None)
    case['summary'] = feedback.summary()
    case['diversity_len'] = len(feedback.state.get('diversity_outputs', {}))
    case['orders'] = sum(op[0] == 'order' for op in case['ops'])
    return case


def main():
    golden, tables = sys.argv[1], sys.argv[2]
    rng = random.Random(20261206)
    cases = [sequence(rng, long=index < LONG) for index in range(SHORT + LONG)]
    Path(tables).write_text(table_source())
    Path(golden).write_text(json.dumps(dict(cases=cases), separators=(',', ':')) + '\n')
    orders = sum(case['orders'] for case in cases)
    records = sum(len(case['ops']) - case['orders'] for case in cases)
    print(f'{len(cases)} sequences, {orders} orders, {records} records; longest diversity table {max(c["diversity_len"] for c in cases)}')


if __name__ == '__main__':
    main()
