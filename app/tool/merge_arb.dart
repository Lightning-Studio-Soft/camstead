// Merges per-feature ARB fragments into lib/l10n/app_<locale>.arb.
//
//   dart run tool/merge_arb.dart          (make l10n runs this, then gen-l10n)
//
// Rules (fail the build):
//  * lib/l10n/fragments/<feature>_<locale>.arb — keys must start with the
//    feature name in camelCase (`today_en.arb` → `todayTitle`). The `core`
//    fragment may use the prefixes in [corePrefixes].
//  * No key may appear in two fragments.
//  * `@key` metadata must follow its key's fragment.
import 'dart:convert';
import 'dart:io';

const corePrefixes = [
  'app',
  'nav',
  'common',
  'error',
  'offline',
  'dev',
  'time',
  'kind',
  'mode',
  'link',
  'gallery',
];

String camel(String snake) {
  final parts = snake.split('_');
  return parts.first +
      parts
          .skip(1)
          .map((p) => p.isEmpty ? '' : p[0].toUpperCase() + p.substring(1))
          .join();
}

void main() {
  final dir = Directory('lib/l10n/fragments');
  if (!dir.existsSync()) {
    stderr.writeln('no fragments dir');
    exit(1);
  }
  final byLocale = <String, Map<String, dynamic>>{};
  final origin = <String, String>{};
  final errors = <String>[];
  final files =
      dir
          .listSync()
          .whereType<File>()
          .where((f) => f.path.endsWith('.arb'))
          .toList()
        ..sort((a, b) => a.path.compareTo(b.path));
  for (final f in files) {
    final name = f.uri.pathSegments.last.replaceAll('.arb', '');
    final idx = name.lastIndexOf('_');
    if (idx < 0) {
      errors.add('${f.path}: name must be <feature>_<locale>.arb');
      continue;
    }
    final feature = name.substring(0, idx);
    final locale = name.substring(idx + 1);
    final Map<String, dynamic> json;
    try {
      json = (jsonDecode(f.readAsStringSync()) as Map).cast<String, dynamic>();
    } on FormatException catch (e) {
      errors.add('${f.path}: invalid JSON: ${e.message}');
      continue;
    }
    final out = byLocale.putIfAbsent(locale, () => {'@@locale': locale});
    final prefix = camel(feature);
    for (final entry in json.entries) {
      final key = entry.key;
      if (key.startsWith('@@')) continue;
      final base = key.startsWith('@') ? key.substring(1) : key;
      final okPrefix = feature == 'core'
          ? corePrefixes.any(base.startsWith)
          : base.startsWith(prefix);
      if (!okPrefix) {
        errors.add(
          '${f.path}: key "$base" must start with ${feature == 'core' ? corePrefixes.join('/') : '"$prefix"'}',
        );
      }
      final seenIn = origin['$locale:$key'];
      if (seenIn != null) {
        errors.add('duplicate key "$key" in ${f.path} and $seenIn');
        continue;
      }
      origin['$locale:$key'] = f.path;
      if (key.startsWith('@') && !json.containsKey(base)) {
        errors.add('${f.path}: metadata "$key" without its key');
      }
      out[key] = entry.value;
    }
  }
  if (errors.isNotEmpty) {
    stderr.writeln(errors.join('\n'));
    exit(1);
  }
  const encoder = JsonEncoder.withIndent('  ');
  for (final e in byLocale.entries) {
    File('lib/l10n/app_${e.key}.arb')
        .writeAsStringSync('${encoder.convert(e.value)}\n');
  }
  stdout.writeln(
    'merged ${files.length} fragments into ${byLocale.length} locale(s)',
  );
}
