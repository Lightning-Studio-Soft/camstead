import 'package:camstead/core/db/app_database.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:path_provider/path_provider.dart';

void main() {
  test(
    'a computer keeps the database in its support folder, not Documents',
    () {
      // Documents is the user's own folder on a computer, and on Linux
      // without xdg-user-dirs there is none: the app wouldn't start.
      expect(
        AppDatabase.desktopOptions.databaseDirectory,
        same(getApplicationSupportDirectory),
      );
      expect(AppDatabase.desktopOptions.databasePath, isNull);
    },
  );

  test('the database opens and keeps hubs', () async {
    final db = AppDatabase.memory();
    addTearDown(db.close);
    expect(await db.hubsDao.all(), isEmpty);
  });
}
