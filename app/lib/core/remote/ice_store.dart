import 'package:camstead/core/api/dto/hub_dto.dart';

/// Where the hub's ICE servers (with TURN credentials) are kept between
/// launches, so the relay works away from home before the hub is reachable.
abstract interface class IceStore {
  Future<IceConfig?> read(String hubId);
  Future<void> write(String hubId, IceConfig config);
}
