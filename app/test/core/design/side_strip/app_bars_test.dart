import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  test(
    "every page's bar is a CsAppBar, so the Duo's strip has its buttons",
    () {
      final bare = RegExp(r'(?<![A-Za-z])(Sliver)?AppBar\(');
      final found = [
        for (final file in Directory('lib').listSync(recursive: true))
          if (file is File &&
              file.path.endsWith('.dart') &&
              !file.path.endsWith('cs_app_bar.dart') &&
              bare.hasMatch(file.readAsStringSync()))
            file.path,
      ];
      expect(found, isEmpty);
    },
  );
}
