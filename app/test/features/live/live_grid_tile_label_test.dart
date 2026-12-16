import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/presentation/widgets/live_grid_tile.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  final l = lookupAppLocalizations(const Locale('en'));
  final camera = DemoHub.cameras(testNow).first;

  test('a tile whose camera sends H.265 this phone can not decode says so '
      '(ADR 0049)', () {
    final tile = LiveTile(
      camera: camera,
      status: TileStatus.offline,
      failure: const AppFailure(FailureKind.unknown, code: 'codec_unsupported'),
    );
    expect(tileStatusLabel(l, tile), "Can't play H.265");
    expect(
      tileStatusLabel(l, LiveTile(camera: camera, status: TileStatus.offline)),
      l.liveGridOffline,
    );
  });
}
