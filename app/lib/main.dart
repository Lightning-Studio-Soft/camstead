import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/push/push_delivery.dart';

Future<void> main(List<String> args) async {
  // The UnifiedPush plugin starts the app this way for a message that came
  // while it was closed: show the notification, don't draw the app.
  if (args.contains('--unifiedpush-bg')) {
    await receiveUnifiedPushInBackground();
    return;
  }
  await bootstrap(Env.fromDefines());
}
