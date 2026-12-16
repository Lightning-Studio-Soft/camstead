import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Debug-only: every shared component in the active theme (dev menu →
/// Components). Each section is also a golden (components_golden_test).
class ComponentGalleryScreen extends StatelessWidget {
  const ComponentGalleryScreen({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final sections = <(String, Widget)>[
      (l.galleryButtons, const GalleryButtons()),
      (l.galleryChips, const GalleryChips()),
      (l.gallerySegmented, const GallerySegmented()),
      (l.galleryBadges, const GalleryBadges()),
      (l.galleryCards, const GalleryCards()),
      (l.gallerySkeleton, const GalleryLoading()),
      (l.galleryToasts, const GalleryToasts()),
      (l.galleryHold, const GalleryHold()),
      (l.galleryEmpty, const GalleryEmpty()),
    ];
    return Scaffold(
      appBar: CsAppBar(title: Text(l.devGallery)),
      body: ListView(
        padding: CsLayout.inset(context, const EdgeInsets.all(CsSpace.screen)),
        children: [
          for (final (title, child) in sections) ...[
            CsSectionHeader(title: title),
            child,
          ],
        ],
      ),
    );
  }
}

class GalleryButtons extends StatelessWidget {
  const GalleryButtons({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsButton(
          label: l.galleryPrimary,
          icon: CsIconsBold.plus,
          onPressed: () {},
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.secondary(label: l.gallerySecondary, onPressed: () {}),
        const SizedBox(height: CsSpace.s8),
        CsButton.destructive(label: l.galleryDestructive, onPressed: () {}),
        const SizedBox(height: CsSpace.s8),
        Row(
          children: [
            CsButton.ghost(label: l.galleryGhost, onPressed: () {}),
            const Spacer(),
            CsCircleButton(
              icon: CsIconsBold.camera,
              semanticsLabel: l.galleryPrimary,
              onPressed: () {},
            ),
            CsCircleButton(
              icon: CsIconsBold.plus,
              variant: CsCircleVariant.primary,
              semanticsLabel: l.galleryPrimary,
              onPressed: () {},
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton(label: l.galleryPrimary, onPressed: null),
      ],
    );
  }
}

class GalleryChips extends StatelessWidget {
  const GalleryChips({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Wrap(
      spacing: CsSpace.s8,
      runSpacing: CsSpace.s8,
      children: [
        CsChip(label: l.kindPeople, selected: true, onTap: () {}),
        CsChip(label: l.kindPets, onTap: () {}),
        CsChip(
          label: l.kindMotion,
          icon: CsIcons.personSimpleRun,
          onTap: () {},
        ),
      ],
    );
  }
}

class GallerySegmented extends StatefulWidget {
  const GallerySegmented({super.key});

  @override
  State<GallerySegmented> createState() => _GallerySegmentedState();
}

class _GallerySegmentedState extends State<GallerySegmented> {
  var _i = 1;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsSegmented<int>(
      selected: _i,
      onChanged: (v) => setState(() => _i = v),
      segments: [
        CsSegment(value: 0, label: l.modeHome, icon: CsIcons.house),
        CsSegment(value: 1, label: l.modeAway, icon: CsIcons.shield),
      ],
    );
  }
}

class GalleryBadges extends StatelessWidget {
  const GalleryBadges({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return Container(
      padding: const EdgeInsets.all(CsSpace.s12),
      decoration: BoxDecoration(
        color: t.colors.scrim,
        borderRadius: t.radii.tileBr,
      ),
      child: Wrap(
        spacing: CsSpace.s8,
        runSpacing: CsSpace.s8,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: [
          CsLiveBadge(label: l.liveBadge, active: false),
          CsActivityBadge(kind: 'person', label: l.kindPerson),
          CsActivityBadge(kind: 'pet', label: l.kindPet),
          CsActivityBadge(kind: 'vehicle', label: l.kindVehicle),
          CsActivityBadge(kind: 'motion', label: l.kindMotion),
          CsActivityBadge(kind: 'person', label: l.kindPerson, compact: true),
        ],
      ),
    );
  }
}

class GalleryCards extends StatelessWidget {
  const GalleryCards({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CsCard(child: Text(l.offlineTitle, style: t.text.headline)),
        const SizedBox(height: CsSpace.s12),
        CsGroup(
          children: [
            CsRow(
              icon: CsIconsFill.palette,
              title: l.settingsAppearance,
              value: l.settingsThemeAuto,
              onTap: () {},
            ),
            CsSwitchRow(
              icon: CsIconsFill.vibrate,
              title: l.settingsHaptics,
              value: true,
              onChanged: (_) {},
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s12),
        CsTickGrid(
          title: l.alertsAbout,
          columns: [
            CsTickColumn(
              title: l.alertsHome,
              icon: CsIcons.house,
              activeIcon: CsIconsFill.house,
              badge: l.alertsNow,
            ),
            CsTickColumn(title: l.alertsAway, icon: CsIcons.shield),
          ],
          lines: [
            CsTickLine(
              id: 'person',
              title: l.kindPeople,
              icon: CsIconsFill.person,
              ticks: const [true, true],
            ),
            CsTickLine(
              id: 'pet',
              title: l.kindPets,
              icon: CsIconsFill.pawPrint,
              ticks: const [false, true],
            ),
          ],
          onChanged: (_, _, {required on}) {},
        ),
      ],
    );
  }
}

class GalleryLoading extends StatelessWidget {
  const GalleryLoading({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Row(
      children: [
        const CsSkeleton(width: 48, height: 48, circle: true),
        const SizedBox(width: CsSpace.s12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              const CsSkeleton(width: 160),
              const SizedBox(height: CsSpace.s8),
              CsSkeleton(height: 12, radius: t.radii.xsBr),
            ],
          ),
        ),
      ],
    );
  }
}

class GalleryToasts extends StatelessWidget {
  const GalleryToasts({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        CsToastView(
          message: CsToastMessage(
            l.galleryToastSuccess,
            kind: CsToastKind.success,
          ),
        ),
        const SizedBox(height: CsSpace.s8),
        CsToastView(
          message: CsToastMessage(
            l.galleryToastError,
            kind: CsToastKind.warning,
            icon: CsIconsFill.wifiSlash,
            actionLabel: l.commonRetry,
            onAction: () {},
          ),
          onAction: () {},
        ),
        const SizedBox(height: CsSpace.s8),
        CsToastView(message: CsToastMessage(l.galleryToastInfo)),
      ],
    );
  }
}

class GalleryHold extends StatelessWidget {
  const GalleryHold({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsHoldButton(
      label: l.liveSiren,
      hint: l.liveSirenHint,
      icon: CsIconsFill.siren,
      onConfirmed: () {},
    );
  }
}

class GalleryEmpty extends StatelessWidget {
  const GalleryEmpty({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsEmptyState(
      icon: CsIconsFill.moonStars,
      title: l.eventsEmptyTitle,
      helper: l.eventsEmptyHelper,
      actionLabel: l.commonRetry,
      onAction: () {},
    );
  }
}
