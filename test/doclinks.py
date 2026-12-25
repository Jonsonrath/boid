#!/usr/bin/env python3
"""doclinks.py [--external] [repository]: check the links of the tracked Markdown files.

Without --external: relative links and #anchors, exit 1 if one points nowhere (no network).
With --external: asks the servers for every http(s) link and lists the dead ones, always exit 0 (other people's
servers must not fail a build)."""
import os
import re
import subprocess
import sys
import urllib.parse
import urllib.request

LINK = re.compile(r'\]\(\s*<?([^)\s>]+)>?(?:\s+"[^"]*")?\s*\)'  # [text](target "title")
                  r'|^ {0,3}\[[^\]^]+\]:\s*<?([^\s>]+)'         # [name]: target
                  r'|\b(?:href|src)="([^"]+)"', re.M)
BARE = re.compile(r'https?://[^\s<>()"\'`\]]+')
# made-up or local addresses in examples
LOCAL = re.compile(r'^https?://(localhost|127\.|\[|10\.|192\.168\.|example\.|[^/]*\.example)|[$*{}…]|\.\.\.')


def prose(text):
    """the text without code blocks and comments: what is in them is not a link"""
    text = re.sub(r'<!--.*?-->', '', text, flags=re.S)
    out, fence = [], None
    for line in text.splitlines():
        mark = re.match(r'\s*(`{3,}|~{3,})', line)
        if fence:
            if mark and mark.group(1).startswith(fence):
                fence = None
        elif mark:
            fence = mark.group(1)
        else:
            out.append(line)
    return '\n'.join(out)


def anchors(text):
    """the anchors GitHub makes of the headings, plus hand-written id= and name="""
    text = prose(text)
    found, seen = set(re.findall(r'<[a-z][^>]*\s(?:id|name)="([^"]+)"', text)), {}
    for title in re.findall(r'^ {0,3}#{1,6}\s+(.*?)(?:\s+#+)?\s*$', text, re.M):
        title = re.sub(r'!?\[([^\]]*)\]\([^)]*\)', r'\1', title)
        title = re.sub(r'<[^>`]+>(?=(?:[^`]*`[^`]*`)*[^`]*$)', '', title)  # HTML tags, but not `<name>` in code
        title = re.sub(r'(?<!\w)_(.+?)_(?!\w)', r'\1', title)
        slug = re.sub(r'[^\w\- ]', '', title.lower()).replace(' ', '-')
        count = seen.get(slug, 0)
        seen[slug] = count + 1
        found.add(f'{slug}-{count}' if count else slug)
    return found


def read(path):
    with open(path, encoding='utf-8') as file:
        return file.read()


def links(root):
    names = subprocess.check_output(['git', '-C', root, 'ls-files', '-z', '--', '*.md'], text=True)
    for name in filter(None, names.split('\0')):
        path = os.path.join(root, name)
        if os.path.islink(path):
            continue
        text = re.sub(r'(`+)(?:(?!\1).)+?\1', '', prose(read(path)))
        targets = [next(filter(None, groups)) for groups in LINK.findall(text)]
        yield name, targets, BARE.findall(text)


def check_relative(root):
    bad = count = 0
    for name, targets, _ in links(root):
        for target in targets:
            if re.match(r'[a-z][a-z0-9+.-]*:|//', target, re.I):
                continue
            count += 1
            path, _, anchor = target.partition('#')
            path = urllib.parse.unquote(path)
            if path.startswith('/'):
                file = os.path.join(root, path.lstrip('/'))
            elif path:
                file = os.path.join(root, os.path.dirname(name), path)
            else:
                file = os.path.join(root, name)
            if not os.path.exists(file):
                print(f'FAIL {name}: {target} (no such file)')
                bad += 1
            elif anchor and file.endswith('.md') and urllib.parse.unquote(anchor) not in anchors(read(file)):
                print(f'FAIL {name}: {target} (no such heading)')
                bad += 1
    print(f'doclinks: {count} relative links, {bad} broken')
    return 1 if bad else 0


def status(url):
    """None if the address answers, else why not. HEAD first; some servers only answer GET."""
    for method in ('HEAD', 'GET'):
        request = urllib.request.Request(url, method=method, headers={'User-Agent': 'boid-doclinks'})
        try:
            with urllib.request.urlopen(request, timeout=30):
                return None
        except Exception as error:  # any failure is a finding, none may stop the run
            why = str(error)
    return why


def check_external(root):
    where = {}
    for name, targets, bare in links(root):
        for url in [t for t in targets if re.match(r'https?://', t)] + [u.rstrip('.,;:!?*_') for u in bare]:
            if not LOCAL.search(url):
                where.setdefault(url.partition('#')[0], set()).add(name)
    bad = 0
    for url in sorted(where):
        why = status(url)
        if why:
            print(f'DEAD {url} ({why}) in {", ".join(sorted(where[url]))}')
            bad += 1
    print(f'doclinks: {len(where)} external addresses, {bad} did not answer')
    return 0


if __name__ == '__main__':
    args = [a for a in sys.argv[1:] if a != '--external']
    repo = args[0] if args else os.path.join(os.path.dirname(os.path.realpath(__file__)), '..')
    sys.exit((check_external if '--external' in sys.argv else check_relative)(repo))
