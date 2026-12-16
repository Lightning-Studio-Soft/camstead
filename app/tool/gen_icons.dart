// Regenerates lib/core/design/cs_icons.dart from a phosphor_flutter source checkout:
//   dart run tool/gen_icons.dart <phosphor_flutter>/lib/src lib/core/design/cs_icons.dart
import 'dart:io';

void main(List<String> args) {
  final src = args[0];
  final out = StringBuffer()
    ..writeln(
      '// GENERATED from Phosphor Icons 2.1 (MIT, assets/fonts/phosphor/LICENSE-Phosphor.txt).',
    )
    ..writeln(
      '// Vendored because phosphor_flutter subclasses IconData, which is final in',
    )
    ..writeln(
      '// Flutter 3.47. Regenerate with tool/gen_icons.dart; do not edit by hand.',
    )
    ..writeln()
    ..writeln("import 'package:flutter/widgets.dart';")
    ..writeln();
  for (final (cls, file, family, doc) in [
    (
      'CsIcons',
      'phosphor_icons_regular.dart',
      'CsPhosphor',
      'Regular weight (chrome, inactive tabs).',
    ),
    (
      'CsIconsBold',
      'phosphor_icons_bold.dart',
      'CsPhosphorBold',
      'Bold weight (small controls, steppers).',
    ),
    (
      'CsIconsFill',
      'phosphor_icons_fill.dart',
      'CsPhosphorFill',
      'Filled (active tabs, highlights).',
    ),
  ]) {
    final text = File('$src/$file').readAsStringSync();
    final re = RegExp(
      r'static const (\w+) = PhosphorFlatIconData\((0x[0-9a-f]+)',
    );
    out
      ..writeln('/// $doc')
      ..writeln('abstract final class $cls {');
    for (final m in re.allMatches(text)) {
      out.writeln(
        "  static const ${m.group(1)} = IconData(${m.group(2)}, fontFamily: '$family'${_mirrors(m.group(1)!) ? ', matchTextDirection: true' : ''});",
      );
    }
    out
      ..writeln('}')
      ..writeln();
  }
  File(args[1]).writeAsStringSync(out.toString());
}

/// Directional glyphs (carets, arrows, sign in/out) mirror in right-to-left
/// languages (Arabic): `Icon` flips them when `matchTextDirection` is set.
bool _mirrors(String name) =>
    RegExp(r'^(caret|arrow)\w*(Left|Right)\w*$').hasMatch(name) ||
    name == 'signIn' ||
    name == 'signOut';
