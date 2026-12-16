import 'package:camstead/core/design/design.dart';
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

import 'real_camera_support.dart';
import 'support.dart';

/// Camera settings on a real Reolink camera in Phone only (2026-10-17's
/// features; see real_camera_support.dart for the defines):
/// 1. the sections and the rows this camera has (the E1 Pro: no
///    floodlight, so the quiet "some settings" line);
/// 2. Detection: person sensitivity one step up, saved, read back from the
///    camera, then one step down to where it was;
/// 3. Privacy masks: one added and saved, the camera's own snapshot dark
///    there, then removed and masks off again as found;
/// 4. Siren, Email alerts and FTP upload opened and read, never changed
///    (no sound: the siren page has no test);
/// 5. Advanced: Users, Time, Firmware (with Check for update, which only
///    asks) and Network opened and read.
/// Only steps 2 and 3 write to the camera, and each puts back what it
/// changed.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  testWidgets('Phone only, a real camera: settings, detection, masks, reads', (
    tester,
  ) async {
    final id = await phoneOnlyWithCamera(tester);
    await openCameraSettings(tester);

    // 1. Sections and rows.
    await shot(tester, 'set_01_camera_settings');
    const rows = [
      'name',
      'groups',
      'hubRecording',
      // The card's one row (its settings, week and space on one page).
      'card',
      'timelapse',
      'detection',
      'masks',
      'ptz',
      'siren',
      'email',
      'ftp',
      'onCamera',
      'users',
      'time',
      'firmware',
      'network',
      'restart',
    ];
    final shown = <String>[];
    // Each row's section, read while it's built (the list is lazy).
    final bySection = <String, List<String>>{};
    for (final r in rows) {
      final row = find.byKey(Key('cameraSettings.$r'));
      await reveal(tester, row);
      if (row.evaluate().isEmpty) continue;
      shown.add(r);
      final group = find.ancestor(
        of: row,
        matching: find.byWidgetPredicate(
          (w) =>
              w.key is ValueKey<String> &&
              (w.key! as ValueKey<String>).value.startsWith(
                'cameraSettings.section.',
              ),
        ),
      );
      final section = group.evaluate().isEmpty
          ? '?'
          : (group.evaluate().first.widget.key! as ValueKey<String>).value
                .substring('cameraSettings.section.'.length);
      (bySection[section] ??= []).add(r);
    }
    await reveal(tester, find.byKey(const Key('cameraSettings.remove')));
    final missing = find
        .byKey(const Key('cameraSettings.missing'))
        .evaluate()
        .isNotEmpty;
    await shot(tester, 'set_02_camera_settings_end');
    final sections = bySection.keys.toList();
    result(
      'sections: ${[for (final e in bySection.entries) '${e.key} (${e.value.join(', ')})'].join('; ')}',
    );
    result('rows: ${shown.join(', ')}');
    result(
      'left out: light ${find.byKey(const Key('cameraSettings.light')).evaluate().isEmpty ? 'hidden' : 'SHOWN'}, '
      'cloud ${find.byKey(const Key('cameraSettings.cloud')).evaluate().isEmpty ? 'hidden (no cloud in this build)' : 'SHOWN'}; '
      '"${l10n.camerasSomeMissing}" ${missing ? 'shown' : 'MISSING'}',
    );
    expect(shown, rows, reason: 'the E1 Pro has every row but the light');
    expect(sections, [
      'camera',
      'recording',
      'detection',
      'controls',
      'delivery',
      'advanced',
    ]);
    expect(find.byKey(const Key('cameraSettings.light')), findsNothing);
    expect(missing, isTrue);
    await scrollToTop(tester);

    // 2. Detection: person sensitivity one step up and back.
    await openRow(
      tester,
      'cameraSettings.detection',
      find.byKey(const Key('detection.person.sensitivity')),
    );
    final slider = find.descendant(
      of: find.byKey(const Key('detection.person.sensitivity')),
      matching: find.byType(Slider),
    );
    double value() => tester.widget<Slider>(slider).value;
    bool ready() => tester.widget<Slider>(slider).onChanged != null;
    await waitUntil(tester, 'detection to load', ready);
    final before = value().round();
    final kinds = [
      for (final k in ['motion', 'person', 'pet'])
        if (find.byKey(Key('detection.$k.sensitivity')).evaluate().isNotEmpty)
          k,
    ];
    result(
      'detection kinds with a sensitivity shown: ${kinds.join(', ')} '
      '(a kind switched off shows only its switch)',
    );
    await shot(tester, 'set_03_detection');

    Future<int?> fromCamera() async {
      final s = (await hub.detection(id)).valueOrNull;
      return s?.types
          .where((t) => t.kind == 'person')
          .firstOrNull
          ?.sensitivity
          ?.value;
    }

    // One step as VoiceOver takes it (the slider's increase/decrease
    // action: start, change, end), which saves at once.
    Future<void> step({required bool up}) async {
      final handle = tester.ensureSemantics();
      try {
        // The slider's semantics are on its leaf render object (the
        // widget's own is above that boundary).
        final node = tester.getSemantics(
          find
              .descendant(
                of: slider,
                matching: find.byWidgetPredicate(
                  (w) => w is LeafRenderObjectWidget,
                ),
              )
              .first,
        );
        final action = up ? SemanticsAction.increase : SemanticsAction.decrease;
        expect(node.getSemanticsData().hasAction(action), isTrue);
        node.owner!.performAction(node.id, action);
      } finally {
        handle.dispose();
      }
      await pumpFor(tester, const Duration(milliseconds: 300));
    }

    Future<void> saved(int want) async {
      await waitFor(
        tester,
        find.text(l10n.detectionSaved),
        timeout: const Duration(seconds: 30),
      );
      await waitUntil(
        tester,
        'the slider back after the save',
        () => ready() && value().round() == want,
        timeout: const Duration(seconds: 30),
      );
      // Read back from the camera: the page's reload, and the hub's own.
      await tester.tap(find.byKey(const Key('detection.reload')));
      await pumpFor(tester, const Duration(milliseconds: 400));
      await waitUntil(tester, 'the reload', ready);
      expect(value().round(), want, reason: 'the camera has it');
      expect(await fromCamera(), want);
    }

    await step(up: true);
    await saved(before + 1);
    await shot(tester, 'set_04_detection_changed');
    result('person sensitivity $before -> ${before + 1}: saved, read back');
    await step(up: false);
    await saved(before);
    result('person sensitivity back to $before: saved, read back');
    await back(tester);

    // 3. Privacy masks: one in the middle, on, then removed and off.
    await openRow(
      tester,
      'cameraSettings.masks',
      find.byKey(const Key('masks.add')),
    );
    final add = find.byKey(const Key('masks.add'));
    await waitUntil(
      tester,
      'masks to load',
      () => tester.widget<CsButton>(add).onPressed != null,
      timeout: const Duration(seconds: 30),
    );
    bool masksOn() => tester
        .widget<CsSwitchRow>(find.byKey(const Key('masks.enabled')))
        .value;
    final wasOn = masksOn();
    final had = (await hub.privacyMasks(id)).valueOrNull!;
    result(
      'masks as found: ${had.enabled ? 'on' : 'off'}, ${had.areas.length} area(s)',
    );
    expect(had.areas, isEmpty, reason: 'the journey starts with no masks');
    await pumpFor(tester, const Duration(seconds: 2));
    await shot(tester, 'set_05_masks');

    const box = (left: 0.40, top: 0.40, right: 0.60, bottom: 0.60);
    Future<({double box, double whole})> picture() async {
      final jpeg = (await hub.snapshot(id)).valueOrNull!;
      return await brightness(
        jpeg,
        left: box.left,
        top: box.top,
        right: box.right,
        bottom: box.bottom,
      );
    }

    final plain = await picture();
    result(
      'snapshot before: middle ${plain.box.toStringAsFixed(1)}, '
      'whole ${plain.whole.toStringAsFixed(1)} (0-255)',
    );

    Future<void> save() async {
      await tapOn(tester, find.byKey(const Key('masks.save')));
      await waitFor(
        tester,
        find.text(l10n.detectionSaved),
        timeout: const Duration(seconds: 30),
      );
      await pumpFor(tester, const Duration(seconds: 1));
    }

    await tapOn(tester, add);
    expect(find.byKey(const Key('masks.area.0')), findsOneWidget);
    expect(masksOn(), isTrue, reason: 'masks come on with the first one');
    await save();
    final on = (await hub.privacyMasks(id)).valueOrNull!;
    expect(on.enabled, isTrue);
    expect(on.areas, hasLength(1));
    final a = on.areas.single;
    result(
      'mask saved and read back: on, 1 area at '
      '${a.x.toStringAsFixed(2)},${a.y.toStringAsFixed(2)} '
      '${a.width.toStringAsFixed(2)}x${a.height.toStringAsFixed(2)}',
    );

    // The camera blacks it out of its own pictures (a moment later).
    var masked = await picture();
    for (var i = 0; i < 6 && masked.box > 20; i++) {
      await pumpFor(tester, const Duration(seconds: 2));
      masked = await picture();
    }
    result(
      'snapshot with the mask: middle ${masked.box.toStringAsFixed(1)}, '
      'whole ${masked.whole.toStringAsFixed(1)}',
    );
    expect(masked.box, lessThan(20), reason: 'black where the mask is');
    if (plain.box > 35) {
      expect(plain.box - masked.box, greaterThan(15));
    }
    // The page again, with a fresh picture: the box shows in it.
    await back(tester);
    await openRow(
      tester,
      'cameraSettings.masks',
      find.byKey(const Key('masks.area.0')),
    );
    await waitUntil(
      tester,
      'masks to load',
      () => tester.widget<CsButton>(add).onPressed != null,
      timeout: const Duration(seconds: 30),
    );
    await pumpFor(tester, const Duration(seconds: 3));
    await shot(tester, 'set_06_masks_on');

    // Removed, and masks back off as found.
    await tapOn(tester, find.byKey(const Key('masks.area.0')));
    await tapOn(tester, find.byKey(const Key('masks.remove')));
    expect(find.byKey(const Key('masks.area.0')), findsNothing);
    if (masksOn() != wasOn) {
      await tapOn(tester, find.byKey(const Key('masks.enabled')));
    }
    expect(masksOn(), wasOn);
    await save();
    final off = (await hub.privacyMasks(id)).valueOrNull!;
    expect(off.enabled, had.enabled);
    expect(off.areas, isEmpty);
    var clear = await picture();
    for (var i = 0; i < 6 && plain.box > 35 && clear.box < 20; i++) {
      await pumpFor(tester, const Duration(seconds: 2));
      clear = await picture();
    }
    result(
      'mask removed: ${off.enabled ? 'on' : 'off'}, ${off.areas.length} areas; '
      'snapshot middle ${clear.box.toStringAsFixed(1)}',
    );
    await shot(tester, 'set_07_masks_removed');
    await back(tester);

    // 4. Siren, email, FTP: read only.
    await openRow(
      tester,
      'cameraSettings.siren',
      find.byKey(const Key('siren.volume')),
    );
    final alarm = find.byKey(const Key('siren.enabled'));
    result(
      'siren settings read: alarm '
      '${alarm.evaluate().isEmpty ? 'n/a' : (tester.widget<CsSwitchRow>(alarm).value ? 'on' : 'off')}'
      ', schedules ${find.byWidgetPredicate((w) => w.key is ValueKey<String> && (w.key! as ValueKey<String>).value.startsWith('siren.schedule.')).evaluate().length}; nothing played',
    );
    await shot(tester, 'set_08_siren');
    await back(tester);

    await openRow(
      tester,
      'cameraSettings.email',
      find.byKey(const Key('email.enabled')),
    );
    result(
      'email read: '
      '${tester.widget<CsSwitchRow>(find.byKey(const Key('email.enabled'))).value ? 'on' : 'off'}',
    );
    await shot(tester, 'set_09_email');
    await back(tester);

    await openRow(
      tester,
      'cameraSettings.ftp',
      find.byKey(const Key('ftp.enabled')),
    );
    result(
      'FTP read: '
      '${tester.widget<CsSwitchRow>(find.byKey(const Key('ftp.enabled'))).value ? 'on' : 'off'}',
    );
    await shot(tester, 'set_10_ftp');
    await back(tester);

    // 5. Advanced: read only, and Check for update (it only asks).
    await openRow(
      tester,
      'cameraSettings.users',
      find.byKey(const Key('users.user.admin')),
    );
    result('users read: admin listed');
    await shot(tester, 'set_11_users');
    await back(tester);

    await openRow(
      tester,
      'cameraSettings.time',
      find.byKey(const Key('time.zone')),
    );
    result('time read: zone row shown');
    await shot(tester, 'set_12_time');
    await back(tester);

    await openRow(
      tester,
      'cameraSettings.firmware',
      find.byKey(const Key('firmware.version')),
    );
    final version = tester
        .widget<CsRow>(find.byKey(const Key('firmware.version')))
        .value;
    await tapOn(tester, find.byKey(const Key('firmware.checkOnline')));
    await waitFor(
      tester,
      find.byKey(const Key('firmware.check')),
      timeout: const Duration(seconds: 60),
    );
    final answer = find
        .descendant(
          of: find.byKey(const Key('firmware.check')),
          matching: find.byType(Text),
        )
        .evaluate()
        .map((e) => (e.widget as Text).data)
        .whereType<String>()
        .join(' · ');
    result('firmware read: $version; check for update: $answer');
    await shot(tester, 'set_13_firmware');
    await back(tester);

    await openRow(
      tester,
      'cameraSettings.network',
      find.byKey(const Key('network.mode')),
    );
    result('network read: mode row shown');
    await shot(tester, 'set_14_network');
    await back(tester);
  });
}
