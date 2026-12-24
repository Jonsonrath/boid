#!/usr/bin/env python3 -I
"""Extract candidate package names per profile from INVENTORY.md (sections B1-B3, C, D, E).
Writes a TSV to stdout: id<TAB>profile<TAB>names(comma)<TAB>resolved(comma, in Void index or local repo)<TAB>application.
Profile = min (Decision tagged [Min+Full]) or full ([Full]) ; rows without a tag are printed as 'untagged' if Approved/Proposed."""
import re, sys, os
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
idx = {l.split('\t')[0] for l in open(f'{root}/research/void-index.tsv')}
local = {re.sub(r'-[^-]+_\d+\.x86_64\.xbps$', '', f) for f in os.listdir(f'{root}/out/binpkgs') if f.endswith('.xbps')}
known = idx | local
sec = None
for line in open(f'{root}/INVENTORY.md'):
    m = re.match(r'^(##+) ([A-Z]\d?)\.', line)
    if m: sec = m.group(2); continue
    if line.startswith('### B4') or not line.startswith('| '): continue
    cols = [c.strip() for c in line.strip().strip('|').split('|')]
    if len(cols) < 6 or not re.match(r'^[A-Z]-\d+$', cols[0]) or cols[0][0] not in 'BCDE': continue
    dec = cols[-1]
    if re.match(r'^(Deferred|Dropped|Rejected|Outside|Optional)', dec) or 'Proposed: drop' in dec or 'not included' in dec: continue
    prof = 'min' if '[Min+Full]' in dec else 'full' if '[Full]' in dec else 'untagged'
    names = []
    for col in (cols[3], cols[4]):
        for n in re.findall(r'`([a-z0-9][a-z0-9+._-]*)`', col):
            if n not in names: names.append(n)
    res = [n for n in names if n in known]
    print('\t'.join([cols[0], prof, ','.join(names), ','.join(res), cols[1]]))
