import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/live/data/live_grid_store.dart';
import 'package:camstead/features/live/domain/live_grid.dart';
import 'package:camstead/features/live/presentation/cubit/live_grid_cubit.dart';
import 'package:camstead/features/live/presentation/screens/live_grid_screen.dart';
import 'package:camstead/features/live/presentation/widgets/live_grid_picker.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_live.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// The live grid with a fixed state (no sessions, no timers).
class _SeededGrid extends LiveGridCubit {
  _SeededGrid(HubRepository hub, LiveGridState s)
    : super(
        hub: hub,
        engine: FakeLiveEngine(),
        store: MemoryLiveGridStore(),
        maxTiles: s.maxTiles,
      ) {
    emit(s);
  }
}

/// Another camera like [c] (the demo has four).
Camera _extra(Camera c, String id, String name) => Camera(
  id: id,
  name: name,
  brand: c.brand,
  host: c.host,
  status: c.status,
  capabilities: c.capabilities,
  streams: c.streams,
);

/// A sheet as it sits over the grid.
Widget _sheet(Widget Function(BuildContext) child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(
              title: context.l10n.liveGridPickTitle,
              scrollable: true,
              child: child(context),
            ),
          ),
        ),
      ),
    );
  },
);

void main() {
  late FakeHubRepository hub;
  final cameras = DemoHub.cameras(testNow);
  final byId = {for (final c in cameras) c.id: c};
  final pictures = {
    for (final c in cameras.where((c) => c.isOnline))
      c.id: assetBytes(DemoHub.sceneAsset(c.id)),
  };

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
    hub = fakeHub();
  });
  tearDownAll(GetIt.I.reset);

  LiveTile tile(
    String id,
    TileStatus status, {
    bool picture = true,
    AppFailure? failure,
  }) => LiveTile(
    camera: byId[id]!,
    status: status,
    view: status == TileStatus.live ? FakeConnection('sub') : null,
    picture: picture ? pictures[id] : null,
    failure: failure,
  );

  Widget grid(LiveGridState s) => BlocProvider<LiveGridCubit>(
    create: (_) => _SeededGrid(hub, s),
    child: const LiveGridView(),
  );

  screenGolden(
    'live grid',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      grid(
        LiveGridState(
          status: LiveGridStatus.ready,
          cameras: cameras,
          tiles: [
            tile(DemoHub.livingId, TileStatus.live),
            tile(DemoHub.doorId, TileStatus.live),
            tile(DemoHub.yardId, TileStatus.connecting),
            tile(DemoHub.garageId, TileStatus.offline, picture: false),
          ],
        ),
      ),
    ),
    // The connecting shimmer and the live dots never settle.
    pump: precacheThenPump(8),
  );

  screenGolden(
    'live grid away',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      grid(
        LiveGridState(
          status: LiveGridStatus.ready,
          cameras: cameras,
          relayAsk: true,
          tiles: [
            tile(DemoHub.livingId, TileStatus.live),
            tile(DemoHub.doorId, TileStatus.held),
            tile(DemoHub.yardId, TileStatus.held),
            tile(DemoHub.garageId, TileStatus.offline, picture: false),
          ],
        ),
      ),
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'live grid states',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      grid(
        LiveGridState(
          status: LiveGridStatus.ready,
          cameras: cameras,
          relayLimited: true,
          relayResetsAt: DateTime.utc(2026, 11),
          tiles: [
            tile(DemoHub.livingId, TileStatus.privacy, picture: false),
            tile(
              DemoHub.doorId,
              TileStatus.notAllowed,
              picture: false,
              failure: const AppFailure(FailureKind.forbidden),
            ),
            tile(DemoHub.yardId, TileStatus.noVideo),
            tile(DemoHub.livingId, TileStatus.relayLimit).copyWith(
              camera: _extra(byId[DemoHub.livingId]!, 'kitchen', 'Kitchen'),
            ),
          ],
        ),
      ),
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'live grid live off',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      grid(
        LiveGridState(
          status: LiveGridStatus.ready,
          cameras: cameras,
          tiles: [
            for (final c in cameras)
              tile(
                c.id,
                TileStatus.notAllowed,
                picture: false,
                failure: const AppFailure(
                  FailureKind.forbidden,
                  code: 'live_off',
                ),
              ),
          ],
        ),
      ),
    ),
    pump: precacheThenPump(4),
  );

  // Tablets and desktops (ADR 0108): 3 × 3.
  wideGolden(
    'live grid',
    (w) => wide(
      spec: w.spec,
      scale: w.scale,
      size: w.size,
      grid(
        LiveGridState(
          status: LiveGridStatus.ready,
          maxTiles: 9,
          cameras: cameras,
          tiles: [
            tile(DemoHub.livingId, TileStatus.live),
            tile(DemoHub.doorId, TileStatus.live),
            tile(DemoHub.yardId, TileStatus.live),
            tile(DemoHub.garageId, TileStatus.offline, picture: false),
            tile(DemoHub.yardId, TileStatus.live).copyWith(
              camera: _extra(byId[DemoHub.yardId]!, 'driveway', 'Driveway'),
            ),
            tile(
              DemoHub.doorId,
              TileStatus.connecting,
            ).copyWith(camera: _extra(byId[DemoHub.doorId]!, 'porch', 'Porch')),
          ],
        ),
      ),
    ),
    pump: precacheThenPump(8),
  );

  screenGolden(
    'live grid empty',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      grid(const LiveGridState(status: LiveGridStatus.ready)),
    ),
  );

  screenGolden(
    'live grid picker',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      _sheet(
        (_) => LiveGridPicker(
          cameras: cameras,
          selection: const [DemoHub.yardId, DemoHub.livingId],
          max: 4,
        ),
      ),
    ),
  );

  screenGolden(
    'live grid picker full',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      _sheet(
        (_) => LiveGridPicker(
          cameras: cameras,
          selection: const [DemoHub.yardId, DemoHub.livingId],
          max: 2,
        ),
      ),
    ),
  );
}
