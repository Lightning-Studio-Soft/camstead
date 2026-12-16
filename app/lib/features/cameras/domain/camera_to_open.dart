import 'package:camstead/core/api/dto/hub_dto.dart';

/// The camera a wide window opens beside the list when nothing is picked
/// (ADR 0108): the one watched last if it's still there and online, else
/// the first online one this device may watch live, else none (the pane
/// then asks to pick one).
String? cameraToOpen(
  List<Camera> cameras, {
  String? last,
  bool Function(String id)? canWatch,
}) {
  bool ok(Camera c) => c.isOnline && (canWatch?.call(c.id) ?? true);
  final watchable = cameras.where(ok);
  return watchable.where((c) => c.id == last).firstOrNull?.id ??
      watchable.firstOrNull?.id;
}
