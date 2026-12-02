"""After paper reproduction, reconcile the selected burst with its arrival ledgers."""
import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path

DEFAULT_PAPER_DIR = Path(__file__).resolve().parents[2] / 'target/paper'

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument(
    '--paper-dir',
    type=Path,
    default=DEFAULT_PAPER_DIR,
    help='directory containing reproduced paper outputs',
)
OUT = parser.parse_args().paper_dir


def rows(name):
    with (OUT / name).open() as f:
        return list(csv.DictReader(f))


for policy in ['shortest', 'local', 'nominal', 'aware']:
    ledger = {r['request_id']: r for r in rows(f'toolagent-1-120000-{policy}.csv')}
    center = int(ledger['1076']['arrival_ns'])
    tied = {i for i, r in ledger.items() if int(r['arrival_ns']) == center}
    winners = defaultdict(dict)
    for s in rows(f'burst-{policy}-scores.csv'):
        assert int(s['time_ns']) == center
        if s['forecast_winner'] == 'true':
            i, f = s['request_id'], s['forecast']
            assert f not in winners[i]
            winners[i][f] = (s['action'], s['worker'])
        if policy in ('nominal', 'aware') and s['request_id'] == '1076' and s['action'] == 'transfer':
            expected = {'Nominal': 10, 'ContentionAware': 20}[s['forecast']]
            assert int(s['blocks_ready_ns']) == expected * 1_000_000
            assert s['forecast_winner'] == 'true'
    assert winners.keys() == tied
    tokens = defaultdict(list)
    receives = Counter()
    arrived = []
    for e in rows(f'burst-{policy}-events.csv'):
        t, i = int(e['time_ns']), e['request_id']
        if e['event'] == 'arrival' and t == center:
            arrived.append(i)
        elif e['event'] == 'decode':
            assert e['worker'] == ledger[i]['worker']
            tokens[i].append(t)
        elif e['event'] == 'receive':
            receives[t - center, e['worker']] += 1
    assert arrived == sorted(tied, key=int)
    for i in tied:
        assert winners[i].keys() == {'Nominal', 'ContentionAware'}
        if policy in ('nominal', 'aware'):
            assert set(winners[i].values()) == {(ledger[i]['action'], ledger[i]['worker'])}
    for i, r in ledger.items():
        ts = tokens[i]
        for key, end in [('first_token_ns', ts[:1]), ('last_token_ns', ts[-1:])]:
            if r[key] and center - 500_000_000 <= int(r[key]) <= center + 5_000_000_000:
                assert end == [int(r[key])], (policy, i, key)
        if r['first_token_ns'] and center - 500_000_000 <= int(r['first_token_ns']) and int(r['last_token_ns']) <= center + 5_000_000_000:
            assert len(ts) == int(r['emitted_tokens'])
    if policy in ('nominal', 'aware'):
        assert receives == {(20_000_000, 'A'): 2, (20_000_000, 'B'): 2}

paired = list(OUT.glob('*-nominal.csv'))
assert len(paired) == 24
for path in paired:
    assert path.read_bytes() == path.with_name(path.name.replace('-nominal', '-aware')).read_bytes()
print('Four burst event/forecast logs reconciled; 24 identical nominal/aware ledger pairs.')
