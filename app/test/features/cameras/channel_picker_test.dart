import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';
import '../../helpers/themed.dart';

/// The add-camera flow at the demo NVR's channel picker.
Future<AddCameraCubit> _atPicker() async {
  final cubit = AddCameraCubit(fakeHub())..manual(DemoHub.nvrHost);
  await cubit.submit(username: 'admin', password: 'pw');
  return cubit;
}

void main() {
  setUp(
    () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
      ..physicalSize = const Size(1170, 2532)
      ..devicePixelRatio = 3,
  );
  tearDown(
    () => TestWidgetsFlutterBinding.instance.platformDispatcher.views.first
        .reset(),
  );

  CsButton submit(WidgetTester tester) =>
      tester.widget<CsButton>(find.byKey(const Key('add.channelsSubmit')));

  testWidgets('lists the NVR cameras and chooses which to add', (tester) async {
    final cubit = await _atPicker();
    addTearDown(cubit.close);
    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const AddCameraView())),
    );
    await tester.pumpAndSettle();

    expect(find.text('Choose cameras'), findsOneWidget);
    expect(find.text('RLN8-410 · ${DemoHub.nvrHost}'), findsOneWidget);
    for (final name in ['Driveway', 'Back Garden', 'Shed', 'Side Path']) {
      expect(find.text(name), findsOneWidget);
    }
    // Empty channels aren't listed; an offline camera is, as offline.
    expect(find.text('Channel 5'), findsNothing);
    expect(find.text('RLC-510A · Offline'), findsOneWidget);
    expect(find.text('Argus 4 Pro · Battery'), findsOneWidget);
    expect(find.text('TrackMix PoE · Pan & tilt'), findsOneWidget);
    expect(find.text('Add 3'), findsOneWidget);

    await tester.tap(find.byKey(const Key('add.channel.1')));
    await tester.pumpAndSettle();
    expect(find.text('Add 2'), findsOneWidget);
    // Screen readers hear which are chosen.
    bool? checked(int channel) => tester
        .widget<Semantics>(
          find
              .ancestor(
                of: find.byKey(Key('add.channel.$channel')),
                matching: find.byType(Semantics),
              )
              .first,
        )
        .properties
        .checked;
    expect((checked(0), checked(1), checked(3)), (true, false, null));

    // An offline camera can't be chosen.
    await tester.tap(find.byKey(const Key('add.channel.3')));
    await tester.pumpAndSettle();
    expect(cubit.state.selected, {0, 2});

    // Select all, then clear: nothing to add.
    await tester.tap(find.text('Select all'));
    await tester.pumpAndSettle();
    expect(find.text('Add 3'), findsOneWidget);
    await tester.tap(find.text('Clear'));
    await tester.pumpAndSettle();
    expect(find.text('Add'), findsOneWidget);
    expect(submit(tester).onPressed, isNull);

    await tester.tap(find.byKey(const Key('add.channel.2')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const Key('add.channelsSubmit')));
    await tester.pumpAndSettle();
    expect(find.text('1 camera ready'), findsOneWidget);
    expect(cubit.state.added.single.capabilities.battery, isTrue);
  });

  testWidgets("an added camera shows as added and can't be chosen", (
    tester,
  ) async {
    final hub = fakeHub();
    final first = AddCameraCubit(hub)..manual(DemoHub.nvrHost);
    await first.submit(username: 'admin', password: 'pw');
    await first.addChannels();
    await first.close();
    final cubit = AddCameraCubit(hub)..manual(DemoHub.nvrHost);
    await cubit.submit(username: 'admin', password: 'pw');
    addTearDown(cubit.close);

    await tester.pumpWidget(
      themedApp(BlocProvider.value(value: cubit, child: const AddCameraView())),
    );
    await tester.pumpAndSettle();
    expect(find.text('Added'), findsNWidgets(3));
    expect(find.text('Select all'), findsNothing);
    expect(submit(tester).onPressed, isNull);
    await tester.tap(find.byKey(const Key('add.channel.0')));
    await tester.pumpAndSettle();
    expect(cubit.state.selected, isEmpty);
    // Back goes to the password, not out of the flow.
    final handled = await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(handled, isTrue);
    expect(cubit.state.step, AddStep.credentials);
  });
}
