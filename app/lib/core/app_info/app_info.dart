import 'package:package_info_plus/package_info_plus.dart';

/// App version for Settings → About.
class AppInfo {
  const AppInfo({required this.version, required this.build});

  static Future<AppInfo> load() async {
    try {
      final p = await PackageInfo.fromPlatform();
      return AppInfo(version: p.version, build: p.buildNumber);
    } on Object {
      return const AppInfo(version: '0.1.0', build: '0');
    }
  }

  final String version;
  final String build;
}
