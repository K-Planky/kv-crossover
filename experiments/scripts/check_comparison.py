"""Independent post-run reconciliation of the frozen experiment (Python 3.11+)."""
import argparse
import csv
import json
import math
from pathlib import Path
import tomllib

EXP_DIR = Path(__file__).resolve().parents[1]
config = tomllib.loads((EXP_DIR / 'paper.toml').read_text())
p = config['protocol']

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    '--paper-dir',
    type=Path,
    default=EXP_DIR / config['crossover']['output_dir'],
    help='directory containing reproduced paper outputs',
)
out = parser.parse_args().paper_dir
policies = ['shortest', 'local', 'nominal', 'aware']


def read(name):
    with (out / (name + '.csv')).open(newline='') as f:
        return list(csv.DictReader(f))


def keyed(name, keys):
    rows = read(name)
    index = {tuple(r[k] for k in keys): r for r in rows}
    assert len(rows) == len(index), name
    return index


window_key = ['trace', 'load', 'window_start_ms']
windows = keyed('windows', window_key + ['policy'])
deltas = keyed('deltas', window_key)
pooled = keyed('pooled', ['trace', 'load', 'policy'])
runs = 0
for trace in ['conversation', 'toolagent']:
    with (EXP_DIR / config['mooncake'][trace]['path']).open() as f:
        source = [(i, json.loads(line)) for i, line in enumerate(f, 1)]
    ticks = sorted({r['timestamp'] for _, r in source})
    gaps = [b - a for a, b in zip(ticks, ticks[1:])]
    assert (len(ticks), min(gaps), max(gaps)) == (1180, 2997, 3003), trace
    for load in p['offered_load_multipliers']:
        load_key = f'{load:g}'
        total_ns = total_n = 0
        successes = [0] * 4
        for start, end in p['measurement_windows_ms']:
            key = trace, load_key, str(start)
            origin = start - p['warmup_ms']
            ns = lambda ms: round((ms - origin) * 1_000_000 / load)
            expected = [(i, ns(r['timestamp'])) for i, r in source
                        if origin <= r['timestamp'] < end + p['followup_ms']
                        and min(r['input_length'], r['output_length']) > 0
                        and r['input_length'] + r['output_length'] <= 8192]
            rates = []
            for idx, policy in enumerate(policies):
                run = key + (policy,)
                rows = read('-'.join(run))
                assert [(int(r['request_id']), int(r['arrival_ns'])) for r in rows] == expected, run
                cohort = [r for r in rows if ns(start) <= int(r['arrival_ns']) < ns(end)]
                def on_time(r):
                    if r['status'] != 'completed':
                        return False
                    first = int(r['first_token_ns'])
                    gaps = int(r['emitted_tokens']) - 1
                    return (first - int(r['arrival_ns']) <= p['ttft_ms'] * 10**6
                            and int(r['last_token_ns']) - first <= gaps * p['tpot_ms'] * 10**6)
                n = len(cohort)
                good = sum(map(on_time, cohort))
                contested = sum(r['contested_opportunity'] == 'true' for r in cohort)
                duration = ns(end) - ns(start)
                rate = good * 1e9 / duration
                s = windows.pop(run)
                for k, v in dict(start_ns=ns(start), end_ns=ns(end), offered=n, on_time=good,
                                 contested=contested).items():
                    assert int(s[k]) == v, (run, k)
                assert math.isclose(float(s['goodput_per_s']), rate), run
                if policy == 'nominal':
                    nominal_contested = contested
                rates.append(rate)
                successes[idx] += good
                runs += 1
            d = deltas.pop(key)
            assert int(d['offered']) == n and int(d['nominal_contested']) == nominal_contested
            assert math.isclose(float(d['nominal_contested_fraction']), nominal_contested / n)
            for k, v in [('aware_minus_nominal_per_s', rates[3] - rates[2]),
                         ('nominal_minus_local_per_s', rates[2] - rates[1])]:
                assert math.isclose(float(d[k]), v, abs_tol=1e-12), (key, k)
            total_ns += duration
            total_n += n
        for policy, good in zip(policies, successes):
            point = pooled.pop((trace, load_key, policy))
            for k, v in [('offered_per_s', total_n), ('goodput_per_s', good)]:
                assert math.isclose(float(point[k]), v * 1e9 / total_ns), (point, k)
assert not (pooled or deltas or windows)
print(f'Reconciled {runs} ledgers with source IDs/times, durations, opportunity counts, deltas and pooled curves.')
