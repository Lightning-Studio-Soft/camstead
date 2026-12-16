import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/sharing/domain/access_draft.dart';
import 'package:camstead/features/sharing/presentation/widgets/access_editor.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// What the approve sheet answered: let them in with [draft], or not.
class PairAnswer {
  const PairAnswer.approve(AccessDraft this.draft) : approve = true;
  const PairAnswer.deny() : approve = false, draft = null;

  final bool approve;
  final AccessDraft? draft;
}

/// The approve sheet for an access request (ADR 0107): when it was asked
/// (and whether from away), then what an invite gives (role, cameras, live
/// view and history, guest hours), Approve and Deny. Pops a [PairAnswer].
class PairApproveForm extends StatefulWidget {
  const PairApproveForm({
    required this.request,
    required this.draft,
    required this.roles,
    required this.cameras,
    required this.groups,
    required this.now,
    required this.timeZone,
    super.key,
  });

  final PairRequestInfo request;

  /// Where the answer starts (a viewer of every camera).
  final AccessDraft draft;
  final List<HubRole> roles;
  final List<Camera> cameras;
  final List<Group> groups;
  final DateTime now;
  final String timeZone;

  @override
  State<PairApproveForm> createState() => _PairApproveFormState();
}

class _PairApproveFormState extends State<PairApproveForm> {
  late AccessDraft _draft = widget.draft;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final r = widget.request;
    final locale = Localizations.localeOf(context).toString();
    final ready = _draft.problem(widget.now) == null;
    return Column(
      key: const Key('pairRequests.sheet'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          joinDot([
            timeAgo(l, r.requestedAt, widget.now, locale),
            if (r.away) l.pairRequestsAway,
          ]),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        AccessEditor(
          draft: _draft,
          roles: widget.roles,
          cameras: widget.cameras,
          groups: widget.groups,
          now: widget.now,
          timeZone: widget.timeZone,
          onChanged: (d) => setState(() => _draft = d),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('pairRequests.approve'),
          label: l.pairRequestsApprove,
          icon: CsIconsBold.check,
          onPressed: ready
              ? () => Navigator.of(context).pop(PairAnswer.approve(_draft))
              : null,
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.destructive(
          key: const Key('pairRequests.deny'),
          label: l.pairRequestsDeny,
          onPressed: () => Navigator.of(context).pop(const PairAnswer.deny()),
        ),
      ],
    );
  }
}
