"""Reject a release if the public package names or versions disagree (Python 3.11+)."""

import argparse
import json
from pathlib import Path
import re
import tomllib


ROOT = Path(__file__).resolve().parents[1]


def check(tag=None):
    def toml(path):
        with (ROOT / path).open('rb') as stream:
            return tomllib.load(stream)

    workspace = toml('Cargo.toml')['workspace']
    version = workspace['package']['version']
    py = toml('python/pyproject.toml')['project']
    js = json.loads((ROOT / 'js/package.json').read_text(encoding='utf-8'))
    cpp = (ROOT / 'cpp/CMakeLists.txt').read_text(encoding='utf-8')
    errors = []
    if tag is not None and tag != f'v{version}':
        errors.append(f'tag {tag!r} does not match v{version}')
    for directory, package in [('python', py), ('js', js)]:
        if (package['name'], package['version']) != ('agent-buddy', version):
            errors.append(f'{directory}: expected agent-buddy {version}')
    if not re.search(r'project\(agent_buddy\s+VERSION\s+' + re.escape(version) + r'\s', cpp):
        errors.append(f'cpp: expected agent_buddy {version}')
    for name in ['agent-buddy-protocol', 'agent-buddy-client', 'agent-buddy-daemon']:
        member = f'crates/{name}'
        crate = toml(f'{member}/Cargo.toml')
        if (member not in workspace['members'] or crate['package']['name'] != name
                or crate['package']['version'] != {'workspace': True}):
            errors.append(f'{name}: does not use workspace name/version')
        if name != 'agent-buddy-daemon' and workspace['dependencies'][name]['version'] != version:
            errors.append(f'{name}: workspace dependency version is stale')
    manifest_path = ROOT / '.release-please-manifest.json'
    config_path = ROOT / 'release-please-config.json'
    if manifest_path.exists():
        manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
        if manifest.get('.') != version:
            errors.append(f'.release-please-manifest.json: expected {version}, got {manifest.get(".")!r}')
    if config_path.exists():
        config = json.loads(config_path.read_text(encoding='utf-8'))
        extra_paths = {
            entry.get('path')
            for entry in config.get('packages', {}).get('.', {}).get('extra-files', [])
            if isinstance(entry, dict)
        }
        required_paths = {
            'Cargo.toml',
            'python/pyproject.toml',
            'js/package.json',
            'cpp/CMakeLists.txt',
            'skills/agent-buddy-driver/SKILL.md',
            'skills/voxy-asset-kit/SKILL.md',
            'skills/voxy-behavior-port/SKILL.md',
        }
        missing_paths = sorted(required_paths - extra_paths)
        if missing_paths:
            errors.append(f'release-please-config.json: missing extra-files {missing_paths}')

    for skill in ('agent-buddy-driver', 'voxy-asset-kit', 'voxy-behavior-port'):
        skill_md = (ROOT / 'skills' / skill / 'SKILL.md').read_text(encoding='utf-8')
        fm = skill_md.split('---', 2)[1] if skill_md.startswith('---') and skill_md.count('---') >= 2 else ''
        expected_hp = f'https://github.com/dcc-mcp/agent-buddy/blob/main/skills/{skill}/SKILL.md'
        if not re.search(rf'^\s*name:\s*{re.escape(skill)}\s*$', fm, re.MULTILINE):
            errors.append(f'skills/{skill}: missing name {skill}')
        if not re.search(rf'^\s*version:\s*["\']?{re.escape(version)}["\']?(?:\s+#.*)?\s*$', fm, re.MULTILINE):
            errors.append(f'skills/{skill}: expected version {version}')
        if not re.search(rf'^\s*homepage:\s*["\']?{re.escape(expected_hp)}["\']?(?:\s+#.*)?\s*$', fm, re.MULTILINE):
            errors.append(f'skills/{skill}: expected official homepage {expected_hp}')
    if errors:
        raise ValueError('; '.join(errors))
    return version


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--tag', help='expected Git tag, e.g. v0.3.0')
    try:
        print(f'DCC Buddy {check(parser.parse_args().tag)}: release identities agree')
    except ValueError as error:
        parser.exit(1, f'{error}\n')
