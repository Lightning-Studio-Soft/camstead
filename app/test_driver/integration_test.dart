// `flutter drive` entry for integration tests on a phone that is only
// connected wirelessly: `flutter test` can't start an app there.
import 'package:integration_test/integration_test_driver.dart';

Future<void> main() => integrationDriver();
