// Regenerates `assets/licenses/hub-licenses.json` from `../hub/Cargo.toml`
// (the normal runtime dependency graph of `camstead-embed`) and `../NOTICE`,
// so Settings → About → Licenses lists every Rust crate, C library (libopus,
// AWS-LC, ring, SQLite, OpenH264) and protocol/port notice the embedded hub
// carries.
//
// Run from `app/`: `nix develop -c make licenses`

import 'dart:convert';
import 'dart:io';

Future<void> main() async {
  final hubManifest = File('../hub/Cargo.toml');
  final noticeFile = File('../NOTICE');
  if (!hubManifest.existsSync() || !noticeFile.existsSync()) {
    stderr.writeln('Run from app/ next to ../hub/Cargo.toml and ../NOTICE');
    exit(1);
  }

  final res = await Process.run('cargo', [
    'metadata',
    '--manifest-path',
    hubManifest.path,
    '--format-version',
    '1',
  ]);
  if (res.exitCode != 0) {
    stderr.writeln('cargo metadata failed:\n${res.stderr}');
    exit(1);
  }

  final meta = jsonDecode(res.stdout as String) as Map<String, dynamic>;
  final workspaceMembers = Set<String>.from(
    (meta['workspace_members'] as List).cast<String>(),
  );
  final packagesById = <String, Map<String, dynamic>>{
    for (final p in (meta['packages'] as List).cast<Map<String, dynamic>>())
      p['id'] as String: p,
  };
  final resolve = meta['resolve'] as Map<String, dynamic>;
  final nodesById = <String, Map<String, dynamic>>{
    for (final n in (resolve['nodes'] as List).cast<Map<String, dynamic>>())
      n['id'] as String: n,
  };

  // BFS from `camstead-embed` following normal (runtime) dependencies only.
  final embedId = packagesById.entries
      .firstWhere((e) => (e.value['name'] as String) == 'camstead-embed')
      .key;
  final visited = <String>{};
  final queue = <String>[embedId];
  while (queue.isNotEmpty) {
    final id = queue.removeLast();
    if (!visited.add(id)) continue;
    final node = nodesById[id];
    if (node == null) continue;
    for (final dep in (node['deps'] as List).cast<Map<String, dynamic>>()) {
      final kinds = (dep['dep_kinds'] as List).cast<Map<String, dynamic>>();
      // `kind == null` means normal runtime dependency (not `dev` or `build`).
      final isNormal = kinds.any((k) => k['kind'] == null);
      if (isNormal) {
        queue.add(dep['pkg'] as String);
      }
    }
  }

  // Collect license texts per crate name (sorted deterministically).
  // `OpenH264` and `jpeg-encoder` already have dedicated `.txt` files in
  // `bundledLicenseFiles`; skip `openh264-src` / `jpeg-encoder` duplicates or
  // include `openh264` wrapper crate cleanly.
  final crateTexts = <String, String>{};
  for (final id in visited) {
    if (workspaceMembers.contains(id)) continue;
    final pkg = packagesById[id]!;
    final name = pkg['name'] as String;
    if (name == 'jpeg-encoder') continue;
    final manifestPath = pkg['manifest_path'] as String;
    final dir = File(manifestPath).parent;
    final text = _readCrateLicenses(name, dir, pkg);
    final prev = crateTexts[name];
    if (prev == null || text.length > prev.length) {
      crateTexts[name] = text;
    }
  }

  // Group packages that share the exact same license text so Flutter's
  // LicensePage groups identical MIT/Apache texts cleanly.
  final grouped = <String, List<String>>{};
  final sortedNames = crateTexts.keys.toList()..sort();
  for (final name in sortedNames) {
    final text = crateTexts[name]!;
    final names = grouped.putIfAbsent(text, () => <String>[])..add(name);
    // Surface well-known C library names alongside their `-sys` crates.
    if (name == 'opusic-sys' && !names.contains('libopus')) {
      names.insert(0, 'libopus');
    } else if (name == 'libsqlite3-sys' && !names.contains('SQLite')) {
      names.insert(0, 'SQLite');
    }
  }

  final entries = <Map<String, dynamic>>[
    {
      'packages': ['Camstead notices'],
      'text': noticeFile.readAsStringSync().trimRight(),
    },
    for (final e in grouped.entries) {'packages': e.value, 'text': e.key},
  ];

  final out = File('assets/licenses/hub-licenses.json');
  out.parent.createSync(recursive: true);
  out.writeAsStringSync(
    '${const JsonEncoder.withIndent('  ').convert(entries)}\n',
  );
  stdout.writeln(
    'Wrote ${out.path}: ${crateTexts.length} crates in ${entries.length} entries '
    '(${out.lengthSync()} bytes)',
  );
}

final _licenseFilePattern = RegExp(
  '^(LICENSE|LICENCE|COPYING|COPYRIGHT|NOTICE|UNLICENSE|THIRD[-_]PARTY)',
  caseSensitive: false,
);

String _readCrateLicenses(
  String name,
  Directory dir,
  Map<String, dynamic> pkg,
) {
  final files = <File>[];
  if (dir.existsSync()) {
    for (final entity in dir.listSync()) {
      if (entity is File) {
        final base = entity.uri.pathSegments.last;
        if (_licenseFilePattern.hasMatch(base) && !base.endsWith('.spdx')) {
          files.add(entity);
        }
      }
    }
    // Nested C library notices inside `-sys` crates.
    for (final sub in [
      'opus/COPYING',
      'aws-lc/LICENSE',
      'aws-lc/THIRD-PARTY-LICENSES.txt',
      'sqlite3/VERSION',
    ]) {
      final f = File('${dir.path}/$sub');
      if (f.existsSync() && sub != 'sqlite3/VERSION') {
        files.add(f);
      }
    }
  }
  files.sort((a, b) => a.path.compareTo(b.path));
  final parts = <String>[];
  final seen = <String>{};
  for (final f in files) {
    try {
      final content = f.readAsStringSync().trim();
      if (content.isNotEmpty && seen.add(content)) {
        parts.add(content);
      }
    } on Object {
      // Skip non-UTF8 files if any.
    }
  }
  if (name == 'libsqlite3-sys') {
    const sqliteBlessing =
        'SQLite (bundled C library)\n'
        'The author disclaims copyright to this source code. In place of a legal notice, '
        'here is a blessing:\n'
        '  May you do good and not evil.\n'
        '  May you find forgiveness for yourself and forgive others.\n'
        '  May you share freely, never taking more than you give.';
    if (seen.add(sqliteBlessing)) parts.insert(0, sqliteBlessing);
  }
  if (parts.isNotEmpty) return parts.join('\n\n---\n\n');

  final spdx = (pkg['license'] as String?) ?? 'Unknown';
  final repo = (pkg['repository'] as String?) ?? '';
  return '$name\nLicense: $spdx${repo.isEmpty ? '' : '\nRepository: $repo'}';
}
