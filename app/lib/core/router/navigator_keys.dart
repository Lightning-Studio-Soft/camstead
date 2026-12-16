import 'package:flutter/widgets.dart';

/// Full-screen routes (camera view, add camera, settings pages) set
/// `parentNavigatorKey: rootNavigatorKey` so they cover the tab bar.
final rootNavigatorKey = GlobalKey<NavigatorState>(debugLabel: 'root');
