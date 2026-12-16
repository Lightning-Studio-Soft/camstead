import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/cameras/domain/camera_to_open.dart';
import 'package:flutter_test/flutter_test.dart';

Camera _camera(String id, {bool online = true}) => Camera(
  id: id,
  name: id,
  brand: 'reolink',
  host: '192.168.1.2',
  status: online ? CameraStatus.online : CameraStatus.offline,
  capabilities: const CameraCapabilities(),
);

void main() {
  final cameras = [
    _camera('garage', online: false),
    _camera('living'),
    _camera('door'),
  ];

  test('the camera watched last, when it is still there and online', () {
    expect(cameraToOpen(cameras, last: 'door'), 'door');
  });

  test('else the first online one', () {
    expect(cameraToOpen(cameras), 'living');
    expect(cameraToOpen(cameras, last: 'garage'), 'living');
    expect(cameraToOpen(cameras, last: 'removed'), 'living');
  });

  test('never a camera this device may not watch live', () {
    expect(
      cameraToOpen(cameras, last: 'door', canWatch: (id) => id != 'door'),
      'living',
    );
    expect(cameraToOpen(cameras, canWatch: (_) => false), isNull);
  });

  test('none when every camera is offline or there are none', () {
    expect(cameraToOpen([_camera('a', online: false)]), isNull);
    expect(cameraToOpen(const []), isNull);
  });
}
