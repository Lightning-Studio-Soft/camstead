import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/features/cameras/presentation/screens/cameras_screen.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final now = DateTime.utc(2026, 10, 9, 12);
  Camera cam(String id) => Camera(
    id: id,
    name: id,
    brand: 'reolink',
    host: '',
    status: CameraStatus.online,
    capabilities: const CameraCapabilities(),
  );

  group('HubRole (ADR 0009)', () {
    test('what each role may do', () {
      expect(
        [for (final r in HubRole.values) r.manages],
        [true, true, false, false, false],
      );
      expect(
        [for (final r in HubRole.values) r.controls],
        [true, true, true, false, false],
      );
    });

    test('owners give any role but owner; admins give the lower three', () {
      expect(HubRole.owner.grantable, [
        HubRole.admin,
        HubRole.member,
        HubRole.viewer,
        HubRole.guest,
      ]);
      expect(HubRole.admin.grantable, [
        HubRole.member,
        HubRole.viewer,
        HubRole.guest,
      ]);
      expect(HubRole.member.grantable, isEmpty);
      expect(HubRole.admin.canEdit(HubRole.admin), isFalse);
      expect(HubRole.admin.canEdit(HubRole.guest), isTrue);
      expect(HubRole.owner.canEdit(HubRole.owner), isFalse);
    });

    test('a role from a newer hub gets the least', () {
      expect(HubRole.fromWire('superuser'), HubRole.viewer);
      expect(HubRole.fromWire('admin'), HubRole.admin);
    });
  });

  group('Scope', () {
    const groups = [
      Group(id: 'g1', name: 'Outside', cameraIds: ['door', 'yard']),
      Group(id: 'g2', name: 'Garage', cameraIds: []),
    ];

    test('sees a camera directly or through a group', () {
      const scope = Scope(all: false, groups: ['g1'], cameras: ['living']);
      expect(scope.sees('door', groups), isTrue);
      expect(scope.sees('living', groups), isTrue);
      expect(scope.sees('garage', groups), isFalse);
      expect(Scope.everything.sees('garage', groups), isTrue);
      expect(const Scope(all: false).isEmpty, isTrue);
      expect(
        scopeCameraCount(scope, [
          for (final id in ['door', 'yard', 'living', 'garage']) cam(id),
        ], groups),
        3,
      );
    });
  });

  group('AccessDraft', () {
    test('a pick needs at least one camera; owners and admins see all', () {
      const pick = AccessDraft(role: HubRole.viewer, scope: Scope(all: false));
      expect(pick.problem(now), AccessProblem.noCameras);
      expect(pick.toggleCamera('door').problem(now), isNull);
      expect(
        pick.toggleGroup('g1').toggleGroup('g1').problem(now),
        AccessProblem.noCameras,
      );
      const admin = AccessDraft(role: HubRole.admin, scope: Scope(all: false));
      expect(admin.problem(now), isNull);
      expect(admin.effectiveScope, Scope.everything);
    });

    test('becoming a guest starts a day of access; leaving drops it', () {
      final guest = const AccessDraft(role: HubRole.viewer)
          .withRole(HubRole.guest, now);
      expect(guest.guest, isNotNull);
      // 24 hours from now, ending by itself (ADR 0042).
      expect(guest.guest!.until, now.add(const Duration(hours: 24)).toUtc());
      expect(guest.lasts, GuestLasts.day);
      expect(guest.problem(now), isNull);
      expect(guest.withRole(HubRole.member, now).guest, isNull);
      final ended = guest.withGuest(GuestAccess(until: now));
      expect(ended.problem(now), AccessProblem.guestEnded);
      final noDays = guest.withGuest(
        guest.guest!.copyWith(
          hours: AccessDraft.freshHours('UTC').copyWith(days: const []),
        ),
      );
      expect(noDays.problem(now), AccessProblem.guestHours);
    });
  });

  group('camera sections', () {
    final cameras = [
      for (final id in ['living', 'door', 'yard', 'garage']) cam(id),
    ];

    test('no groups: one untitled section', () {
      expect(cameraSections(cameras, const [], other: 'Other'), [
        (null, cameras),
      ]);
    });

    test('groups in order, a camera in several, then the rest', () {
      final sections = cameraSections(cameras, const [
        Group(id: 'g1', name: 'Outside', cameraIds: ['yard', 'door']),
        Group(id: 'g2', name: 'Empty', cameraIds: ['gone']),
        Group(id: 'g3', name: 'Front', cameraIds: ['door']),
      ], other: 'Other');
      expect([for (final s in sections) s.$1], ['Outside', 'Front', 'Other']);
      // Cameras keep the grid's order inside a section.
      expect([for (final c in sections.first.$2) c.id], ['door', 'yard']);
      expect([for (final c in sections.last.$2) c.id], ['living', 'garage']);
    });
  });
}
