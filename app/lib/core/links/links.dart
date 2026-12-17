import 'package:camstead/core/logging/log.dart';
import 'package:url_launcher/url_launcher.dart';

/// Pages on mycamstead.com the app links to (App Review asks for the
/// privacy policy in the app).
abstract final class SiteLinks {
  static final Uri privacy = Uri.parse('https://mycamstead.com/privacy');
  static final Uri terms = Uri.parse('https://mycamstead.com/terms');
  static final Uri support = Uri.parse('https://mycamstead.com/support');

  /// How to set up a hub: a computer, or an old Android phone (ADR 0103).
  static final Uri hub = Uri.parse('https://mycamstead.com/hub');

  /// The desktop apps and the phone stores (ADR 0109): Settings' "Update
  /// available" opens it.
  static final Uri download = Uri.parse('https://mycamstead.com/download');

  /// The source code (ADR 0026, MPL-2.0 section 3.2): About links it.
  static final Uri source = Uri.parse(
    'https://github.com/Lightning-Studio-Soft/camstead',
  );
}

/// Opens web pages in the system's in-app browser.
abstract final class Links {
  /// Tests replace it to see what was opened.
  static Future<bool> Function(Uri uri) opener = _launch;

  static Future<bool> open(Uri uri) => opener(uri);

  /// Tests replace it to see what was opened outside the app.
  static Future<bool> Function(Uri uri) externalOpener = _launchExternal;

  /// In the phone's own browser, whose address the owner can copy (Google
  /// Nest's consent page, ADR 0064).
  static Future<bool> openExternal(Uri uri) => externalOpener(uri);

  static Future<bool> _launch(Uri uri) async {
    try {
      return await launchUrl(uri, mode: LaunchMode.inAppBrowserView);
    } on Object catch (e) {
      Log.w('links', 'could not open $uri', e);
      return false;
    }
  }

  static Future<bool> _launchExternal(Uri uri) async {
    try {
      return await launchUrl(uri, mode: LaunchMode.externalApplication);
    } on Object catch (e) {
      // The page's address carries no secret, but keep it out of the log.
      Log.w('links', 'could not open ${uri.host}', e);
      return false;
    }
  }
}
